//! The command line, also for scripts that want a report without a window.
use std::ffi::OsString;
use std::path::PathBuf;

use crate::core::scan::{Options, Scan, State};
use crate::core::{report, snapshot};
use crate::sys;

pub const HELP: &str = "DiskCanopy shows which folders and files use up a disk.

  DiskCanopy [FOLDER or SAVED SCAN]...        open the window
  DiskCanopy --export FILE FOLDER             write a report (.csv, .html, .xml or .txt)
             --files                          with files, not only folders
             --depth N                        only N levels deep
  DiskCanopy --save FILE.dcscan FOLDER        save a scan to open or compare later
  DiskCanopy --version | --help

--export and --save open no window. Exit codes: 0 done, 2 wrong use, 3 scan failed, 4 file not written.";

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Args {
    pub export: Option<PathBuf>,
    pub save: Option<PathBuf>,
    pub files: bool,
    pub depth: Option<usize>,
    pub paths: Vec<OsString>,
    pub help: bool,
    pub version: bool,
}

impl Args {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
        let mut out = Args::default();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            let mut value = |what: &str| it.next().ok_or(format!("{what} needs a value."));
            match a.to_str() {
                Some("--export") => out.export = Some(value("--export")?.into()),
                Some("--save") => out.save = Some(value("--save")?.into()),
                Some("--files") => out.files = true,
                Some("--depth") => {
                    let n = value("--depth")?;
                    out.depth = Some(n.to_str().and_then(|n| n.parse().ok()).ok_or("--depth needs a number.")?);
                }
                Some("--help" | "-h" | "/?") => out.help = true,
                Some("--version" | "-V") => out.version = true,
                Some(o) if o.starts_with("--") => return Err(format!("Unknown option {o}.")),
                _ => out.paths.push(a),
            }
        }
        if (out.export.is_some() || out.save.is_some()) && out.paths.len() != 1 {
            return Err("Name one folder to scan.".into());
        }
        Ok(out)
    }

    pub fn wants_window(&self) -> bool {
        self.export.is_none() && self.save.is_none() && !self.help && !self.version
    }
}

/// Does the work of `--export` and `--save`. Returns the exit code.
pub fn run(args: &Args) -> u8 {
    if args.help {
        println!("{HELP}");
        return 0;
    }
    if args.version {
        println!("DiskCanopy {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let Some(root) = args.paths.first().and_then(|p| sys::full_path(p)) else {
        eprintln!("Name one folder to scan.");
        return 2;
    };
    let scan = Scan::new(&root, Options::default());
    scan.start(0, || {});
    scan.wait();
    if scan.state() != State::Done {
        eprintln!("{}", scan.error());
        return 3;
    }
    let export = args.export.as_ref().map(|file| {
        let format = report::Format::for_file(file);
        let o = report::Options { format, files: args.files, max_depth: args.depth, ..Default::default() };
        report::export_tree(&scan, 0, &o, file)
    });
    let save = args.save.as_ref().map(|file| snapshot::save(&scan, file));
    let errors: Vec<String> = [export, save].into_iter().flatten().filter_map(Result::err).collect();
    errors.iter().for_each(|e| eprintln!("{e}"));
    if errors.is_empty() { 0 } else { 4 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(a: &[&str]) -> Result<Args, String> {
        Args::parse(a.iter().map(OsString::from))
    }

    #[test]
    fn options() {
        let a = parse(&["--export", "r.csv", "folder", "--files", "--depth", "3"]).unwrap();
        assert_eq!((a.export, a.files, a.depth), (Some("r.csv".into()), true, Some(3)));
        assert!(parse(&["a", "b"]).unwrap().wants_window());
        assert!(!parse(&["--help"]).unwrap().wants_window());
        for bad in [&["--export", "r.csv"][..], &["--depth", "x", "a"], &["--save"], &["--sav", "x"]] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
