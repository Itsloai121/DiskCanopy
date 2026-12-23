//! Times each part of the engine on a real folder: `cargo bench -- C:\`
use std::time::Instant;

use diskcanopy::core::analysis::{self, Metric};
use diskcanopy::core::scan::{Options, Scan};
use diskcanopy::core::search::{self, Query};
use diskcanopy::core::{snapshot, treemap};
use diskcanopy::sys;

fn timed<T>(what: &str, work: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = work();
    println!("{what:<12}{:>9.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    out
}

fn main() {
    let Some(root) = std::env::args_os().skip(1).find(|a| !a.to_string_lossy().starts_with("--")) else { return };
    let root = sys::full_path(&root).expect("a folder");
    let never: &(dyn Fn() -> bool + Sync) = &|| false;
    for _ in 0..3 {
        let scan = Scan::new(&root, Options::default());
        timed("scan", || {
            scan.start(0, || {});
            scan.wait();
        });
        let s = scan.store();
        println!("{:>12} entries, {} bytes, {} on disk, {}", s.count(), s.size(0), s.alloc(0), scan.method());
        timed("analyze", || analysis::analyze(s, 0, 1000, never));
        let q = Query::parse("*.dll").expect("valid");
        timed("search", || search::search(s, 0, &q, never));
        let style = treemap::Style {
            background: 0,
            folder: 0,
            folder_alt: 0,
            category: [0x808080; 8],
            scale: 1.0,
            header_height: 20.0,
            header_depth: 3,
        };
        timed("treemap", || treemap::build(s, 0, Metric::Size, 1600, 900, &style, never));
        let file = std::env::temp_dir().join("diskcanopy-bench.dcscan");
        timed("save", || snapshot::save(&scan, &file)).expect("saved");
        println!("{:>12} bytes", std::fs::metadata(&file).map_or(0, |m| m.len()));
        timed("load", || snapshot::load(&file)).expect("loaded");
        let _ = std::fs::remove_file(&file);
        timed("free", || drop(scan));
    }
}
