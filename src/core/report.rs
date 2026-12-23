//! Reports as spreadsheet, web page, text or XML.
use std::cmp::Reverse;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use super::scan::Scan;
use super::store::Store;
use super::text::{Unit, format_count, format_date, format_percent, format_size, show};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Format {
    #[default]
    Csv,
    Text,
    Html,
    Xml,
}

impl Format {
    /// Chosen by the file name; anything unknown becomes a spreadsheet.
    pub fn for_file(path: &Path) -> Format {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("html" | "htm") => Format::Html,
            Some("xml") => Format::Xml,
            Some("txt") => Format::Text,
            _ => Format::Csv,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub format: Format,
    /// None = everything.
    pub max_depth: Option<usize>,
    /// Only folders by default.
    pub files: bool,
    pub unit: Unit,
}

/// What a list in the window is showing.
#[derive(Default, Clone, Debug)]
pub struct Table {
    pub title: String,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Writes to a temporary file first, so a failed export never leaves half a file behind.
/// The error is meant for the user.
pub fn write_file(path: &Path, fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> Result<(), String> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    let part: PathBuf = path.with_file_name(name);
    let write = || {
        let mut w = BufWriter::with_capacity(1 << 20, File::create(&part)?);
        fill(&mut w)?;
        w.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
        std::fs::rename(&part, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Could not write {}. {e}", path.display())
    })
}

fn csv_field(v: &str) -> String {
    // A spreadsheet would run a name that starts like a formula, so such names are marked as text.
    let mark = if v.starts_with(['=', '+', '@', '-', '\t', '\r']) { "'" } else { "" };
    let s = format!("{mark}{v}");
    if s.contains([',', '"', '\r', '\n', ';']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

fn markup(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            c if c >= ' ' || c == '\t' => out.push(c),
            _ => {}
        }
    }
    out
}

const HTML_HEAD: &str = "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>DiskCanopy report</title><style>\
:root{color-scheme:light dark}\
body{font:14px/1.45 'Segoe UI',system-ui,sans-serif;margin:32px auto;max-width:1100px;padding:0 20px}\
h1{font-size:22px;margin:0 0 4px}p{opacity:.7;margin:0 0 20px}table{border-collapse:collapse;width:100%}\
th,td{padding:5px 10px;text-align:right;border-bottom:1px solid #8883;white-space:nowrap}\
th:first-child,td:first-child{text-align:left;white-space:normal;word-break:break-word}\
th{position:sticky;top:0;background:Canvas}\
td.b{background-repeat:no-repeat;background-image:linear-gradient(#2f9e7a40,#2f9e7a40)}\
@media print{body{margin:0;max-width:none}th{position:static}}</style></head><body>";
const XML_HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
const BOM: &str = "\u{FEFF}"; // tells spreadsheets that the text is UTF-8

enum Step {
    Open(u32, usize),
    Close(usize),
}

pub fn export_tree(scan: &Scan, top: u32, o: &Options, file: &Path) -> Result<(), String> {
    write_file(file, |w| write_tree(scan, top, o, w))
}

fn write_tree(scan: &Scan, top: u32, o: &Options, w: &mut dyn Write) -> io::Result<()> {
    let s = scan.store();
    let t = s.totals(top);
    let top_path = s.show_path(top);
    let when = format_date(scan.finished_at(), true);
    let summary = format!(
        "{} in {} files and {} folders, scanned {when}",
        format_size(t.size, o.unit),
        format_count(t.files.into()),
        format_count(t.dirs.into())
    );
    match o.format {
        Format::Csv => {
            write!(w, "{BOM}Path,Size (bytes),Allocated (bytes),Files,Folders,% of parent,Last modified,Type\r\n")?;
        }
        Format::Text => write!(w, "{top_path}\r\n{summary}\r\n\r\n")?,
        Format::Html => writeln!(
            w,
            "{HTML_HEAD}<h1>{}</h1><p>{}</p><table><tr><th>Name</th><th>Size</th><th>Allocated</th><th>Files</th>\
             <th>Folders</th><th>% of parent</th><th>Last modified</th></tr>",
            markup(&top_path),
            markup(&summary)
        )?,
        Format::Xml => writeln!(w, "{XML_HEAD}<scan path=\"{}\" date=\"{when}\">", markup(&top_path))?,
    }
    let mut steps = vec![Step::Open(top, 0)];
    while let Some(step) = steps.pop() {
        let (i, depth) = match step {
            Step::Open(i, depth) => (i, depth),
            Step::Close(depth) => {
                writeln!(w, "{:1$}</folder>", "", depth * 2 + 2)?;
                continue;
            }
        };
        let mut kids: Vec<u32> = Vec::new();
        if s.is_dir(i) && o.max_depth.is_none_or(|m| depth < m) {
            kids.extend(s.children(i).filter(|c| o.files || s.is_dir(*c)));
            kids.sort_by_key(|c| (s.size(*c), Reverse(*c))); // the largest is taken from the end first
        }
        write_item(s, i, top, depth, kids.is_empty(), o, w)?;
        if o.format == Format::Xml && !kids.is_empty() {
            steps.push(Step::Close(depth));
        }
        steps.extend(kids.into_iter().map(|c| Step::Open(c, depth + 1)));
    }
    match o.format {
        Format::Html => writeln!(w, "</table></body></html>"),
        Format::Xml => writeln!(w, "</scan>"),
        _ => Ok(()),
    }
}

fn write_item(s: &Store, i: u32, top: u32, depth: usize, leaf: bool, o: &Options, w: &mut dyn Write) -> io::Result<()> {
    let dir = s.is_dir(i);
    let t = s.totals(i);
    let files = if dir { t.files } else { 1 };
    let share = if i == top { 1.0 } else { t.size as f64 / s.size(s.parent(i)).max(1) as f64 };
    let changed = format_date(s.mtime(i), true);
    let name = || if i == top { s.show_path(i) } else { s.show_name(i).into_owned() };
    match o.format {
        Format::Csv => write!(
            w,
            "{},{},{},{files},{},{:.2},{changed},{}\r\n",
            csv_field(&s.show_path(i)),
            t.size,
            t.alloc,
            t.dirs,
            share * 100.0,
            if dir { "Folder" } else { "File" }
        ),
        Format::Text => {
            let end = if dir && i != top { show(&[s.sep()]).into_owned() } else { String::new() };
            write!(w, "{:>12}  {:2$}{3}{end}\r\n", format_size(t.size, o.unit), "", depth * 2, name())
        }
        Format::Html => {
            let count = |n: u32| if dir { format_count(n.into()) } else { String::new() };
            writeln!(
                w,
                "<tr><td class=\"b\" style=\"padding-left:{}px;background-size:{:.2}% 100%\">{}</td><td>{}</td><td>{}</td>\
                 <td>{}</td><td>{}</td><td>{}</td><td>{changed}</td></tr>",
                10 + depth * 18,
                100.0 * t.size as f64 / s.size(top).max(1) as f64,
                markup(&name()),
                format_size(t.size, o.unit),
                format_size(t.alloc, o.unit),
                count(files),
                count(t.dirs),
                format_percent(share)
            )
        }
        Format::Xml => {
            let tag = if dir { "folder" } else { "file" };
            write!(w, "{:1$}<{tag} name=\"{2}\"", "", depth * 2 + 2, markup(&name()))?;
            write!(w, " size=\"{}\" allocated=\"{}\"", t.size, t.alloc)?;
            if dir {
                write!(w, " files=\"{files}\" folders=\"{}\"", t.dirs)?;
            }
            writeln!(w, " modified=\"{changed}\"{}", if leaf { "/>" } else { ">" })
        }
    }
}

/// Tab-separated, for the clipboard.
pub fn table_text(t: &Table) -> String {
    let line = |cells: &Vec<String>| cells.join("\t") + "\r\n";
    std::iter::once(&t.header).chain(&t.rows).map(line).collect()
}

pub fn export_table(t: &Table, file: &Path) -> Result<(), String> {
    write_file(file, |w| match Format::for_file(file) {
        Format::Text => w.write_all(table_text(t).as_bytes()),
        Format::Csv => {
            write!(w, "{BOM}")?;
            for row in std::iter::once(&t.header).chain(&t.rows) {
                let cells: Vec<String> = row.iter().map(|c| csv_field(c)).collect();
                write!(w, "{}\r\n", cells.join(","))?;
            }
            Ok(())
        }
        Format::Html => {
            let row = |cells: &[String], tag: &str| -> String { cells.iter().map(|c| format!("<{tag}>{}</{tag}>", markup(c))).collect() };
            writeln!(w, "{HTML_HEAD}<h1>{}</h1><table><tr>{}</tr>", markup(&t.title), row(&t.header, "th"))?;
            for r in &t.rows {
                writeln!(w, "<tr>{}</tr>", row(r, "td"))?;
            }
            writeln!(w, "</table></body></html>")
        }
        Format::Xml => {
            writeln!(w, "{XML_HEAD}<table title=\"{}\">", markup(&t.title))?;
            for r in &t.rows {
                write!(w, "  <row>")?;
                for (h, c) in t.header.iter().zip(r) {
                    write!(w, "<cell column=\"{}\">{}</cell>", markup(h), markup(c))?;
                }
                writeln!(w, "</row>")?;
            }
            writeln!(w, "</table>")
        }
    })
}
