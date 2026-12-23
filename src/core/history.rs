//! Remembers the size of every finished scan, one tab-separated line each.
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;

use super::scan::Scan;
use super::text::same_ignoring_case;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub when: u32,
    pub size: u64,
    pub alloc: u64,
    pub files: u64,
}

pub fn append(file: &Path, scan: &Scan) -> io::Result<()> {
    let root = scan.show_root();
    if root.contains(['\t', '\n', '\r']) {
        return Ok(()); // such a name would break the line format
    }
    let t = scan.store().totals(0);
    let line = format!("{}\t{}\t{}\t{}\t{root}\n", scan.finished_at(), t.size, t.alloc, t.files);
    OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())
}

/// All points for one folder, oldest first. Lines that make no sense are skipped.
pub fn read(file: &Path, root: &str) -> Vec<Point> {
    let text = std::fs::read(file).unwrap_or_default();
    let mut points: Vec<Point> = String::from_utf8_lossy(&text).lines().filter_map(|l| parse(l, root)).collect();
    points.sort_by_key(|p| p.when);
    points
}

fn parse(line: &str, root: &str) -> Option<Point> {
    let mut f = line.splitn(5, '\t');
    let p = Point {
        when: f.next()?.trim().parse().ok()?,
        size: f.next()?.parse().ok()?,
        alloc: f.next()?.parse().ok()?,
        files: f.next()?.parse().ok()?,
    };
    let path = f.next()?.trim_end_matches('\r');
    let same = if cfg!(target_os = "linux") { path == root } else { same_ignoring_case(path.as_bytes(), root.as_bytes()) };
    same.then_some(p)
}
