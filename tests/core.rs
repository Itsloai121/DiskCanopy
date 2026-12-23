//! Engine tests. They build their own folder trees in the temporary folder and touch nothing else.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use diskcanopy::core::analysis::{self, Category, Metric};
use diskcanopy::core::compare::Comparison;
use diskcanopy::core::protect::Protected;
use diskcanopy::core::report::{self, Format, Table};
use diskcanopy::core::scan::{Options, Scan, State};
use diskcanopy::core::search::{self, Query};
use diskcanopy::core::store::{Store, flag};
use diskcanopy::core::text::*;
use diskcanopy::core::{dupes, history, snapshot, treemap};
use diskcanopy::sys;
use tempfile::TempDir;

const NEVER: &(dyn Fn() -> bool + Sync) = &|| false;

fn temp() -> TempDir {
    tempfile::Builder::new().prefix("DiskCanopyTests-").tempdir().unwrap()
}

/// The long form, because systems hand out shortened or linked temporary folders.
fn bytes(p: &Path) -> Vec<u8> {
    let p = fs::canonicalize(p).unwrap_or_else(|_| fs::canonicalize(p.parent().unwrap()).unwrap().join(p.file_name().unwrap()));
    sys::full_path(p.as_os_str()).unwrap()
}

fn put(p: PathBuf, n: usize) {
    put_filled(p, n, b'x');
}
fn put_filled(p: PathBuf, n: usize, with: u8) {
    let p = sys::io_path(&sys::full_path(p.as_os_str()).unwrap());
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, vec![with; n]).unwrap();
}

fn scan_with(root: &Path, options: Options) -> Arc<Scan> {
    let s = Scan::new(&bytes(root), options);
    s.start(0, || {});
    s.wait();
    s
}
fn scan(root: &Path) -> Arc<Scan> {
    scan_with(root, Options::default())
}

fn at(s: &Store, path: &[&str]) -> Option<u32> {
    path.iter().try_fold(0, |n, part| s.find_child(n, part.as_bytes()))
}

#[test]
fn sizes_and_numbers() {
    let auto = |n| format_size(n, Unit::Auto);
    assert_eq!(auto(0), "0 B");
    assert_eq!(auto(1023), "1,023 B");
    assert_eq!(auto(1024), "1.0 KB");
    assert_eq!(auto(1_048_575), "1.0 MB");
    assert_eq!(auto(1536 << 20), "1.5 GB");
    assert_eq!(auto(u64::MAX), "16.0 EB");
    assert_eq!(format_size(1536, Unit::Bytes), "1,536 B");
    assert_eq!(format_size(5 << 30, Unit::MB), "5,120.0 MB");
    assert_eq!(format_delta(-2048, Unit::Auto), "\u{2212}2.0 KB");
    assert_eq!(format_delta(i64::MIN, Unit::Auto), "\u{2212}8.0 EB");
    assert_eq!(format_delta(1, Unit::Auto), "+1 B");
    assert_eq!(format_count(1_234_567), "1,234,567");
    assert_eq!(format_count(100), "100");
    assert_eq!(format_percent(0.1234), "12.3 %");
    assert_eq!(format_percent(f64::NAN), "0.0 %");
    assert_eq!(format_date(0, true), "");
    assert_eq!(format_date(1_700_000_000, false).len(), 10);
    assert_eq!(format_duration(125.0), "2 min 5 s");
    assert_eq!(parse_size("1.5gb"), Some(1_610_612_736));
    assert_eq!(parse_size("7"), Some(7));
    for bad in ["12 parsecs", "", "gb", "1.2.3", "99999999999tb"] {
        assert_eq!(parse_size(bad), None, "{bad}");
    }
    assert_eq!(parse_age("2d"), Some(172_800));
    assert_eq!(parse_age("x"), None);
}

#[test]
fn names() {
    assert!(wildcard_match("*.txt", "readme.TXT"));
    assert!(!wildcard_match("*.txt", "readme.txt.bak"));
    assert!(wildcard_match("a*b?d", "axxbcd"));
    assert!(wildcard_match("*", ""));
    assert!(wildcard_match("ملف*", "ملف جديد.pdf"));
    let less = |a: &str, b: &str| compare_names(a.as_bytes(), b.as_bytes()).is_lt();
    assert!(less("file2", "FILE10"));
    assert!(less("a", "b") && less("a", "aa"));
    assert!(compare_names(b"abc", b"ABC").is_eq());
    assert!(compare_names(b"99999999999999999999999", b"99999999999999999999998").is_gt());
    assert!(contains_ignoring_case("Große DATEI", "datei"));
    assert_eq!(extension(b"a.tar.gz"), b"gz");
    assert_eq!(extension(b".gitignore"), b"");
    assert_eq!(extension(b"name."), b"");
    assert_eq!(Category::of_file(b"FILM.Mp4"), Category::Video);
    assert_eq!(Category::of_file(b"x.abcdefghijklmnopqrstuvwxyz"), Category::Other);
}

#[cfg(windows)]
#[test]
fn typed_paths_become_full_paths() {
    let full = |s: &str| String::from_utf8(sys::full_path(s.as_ref()).unwrap()).unwrap();
    assert_eq!(full("\"c:/\""), r"C:\");
    assert_eq!(full("c:"), r"C:\");
    assert_eq!(full(r"C:\Windows\"), r"C:\Windows");
    assert_eq!(full(r"C:\Windows\."), r"C:\Windows");
    assert_eq!(full(r"\\?\C:\a b\..\c"), r"C:\c");
    assert_eq!(full(r"\\?\UNC\server\share\x"), r"\\server\share\x");
    assert_eq!(sys::full_path("  \" ".as_ref()), None);
    assert!(!sys::is_ambiguous(br"C:\a\b.txt"));
    for p in [r"C:\a.\b", r"C:\a\b ", r"C:\a\b.txt:stream", "C:\\a\\b\u{1}"] {
        assert!(sys::is_ambiguous(p.as_bytes()), "{p}");
    }
}

#[cfg(unix)]
#[test]
fn typed_paths_become_full_paths() {
    let full = |s: &str| String::from_utf8(sys::full_path(s.as_ref()).unwrap()).unwrap();
    assert_eq!(full("/"), "/");
    assert_eq!(full("/usr//lib/../bin/."), "/usr/bin");
    assert_eq!(full("/../a/"), "/a");
    assert!(full("x").starts_with('/') && full("x").ends_with("/x"));
    assert_eq!(sys::full_path("".as_ref()), None);
}

#[test]
fn protected_folders_on_windows() {
    let folder = |s: &str| s.as_bytes().to_vec();
    let p = Protected {
        folders: [r"C:\Program Files", r"C:\Users", r"C:\Users\me", r"C:\Users\me\AppData\Local", r"C:\Users\me\OneDrive\Desktop", ""]
            .map(folder)
            .to_vec(),
        whole: vec![folder(r"C:\Windows")],
        except: vec![folder(r"C:\Windows\Temp")],
        sep: b'\\',
    };
    for path in [
        r"C:\",
        r"D:\",
        "C:",
        "",
        r"C:\windows",
        r"C:\Windows\",
        r"C:\Windows\System32",
        r"C:\Windows\WinSxS\x",
        r"C:\Windows\Temp",
        r"c:\users\ME",
        r"C:\Users\me\AppData",
        r"C:\Users\me\AppData\Local",
        r"C:\Users\me\OneDrive",
        r"C:\Users\me\OneDrive\Desktop",
        r"C:\games\..\Windows",
        r"C:\Windows\Temp\..\System32",
    ] {
        assert!(p.has(path.as_bytes()), "{path}");
    }
    for path in [
        r"C:\Windows.old",
        r"C:\Windows\Temp\a.log",
        r"C:\Users\me\Downloads",
        r"C:\Users\me\AppData\Local\Temp",
        r"C:\Program Files\App",
        r"C:\Users\mem",
        r"C:\games",
        r"D:\Windows",
    ] {
        assert!(!p.has(path.as_bytes()), "{path}");
    }
}

#[test]
fn this_computers_own_folders_are_protected() {
    let p = sys::protected();
    let home = sys::full_path(std::env::home_dir().unwrap().as_os_str()).unwrap();
    assert!(p.has(&home));
    assert!(!p.has(&sys::join(&home, b"DiskCanopy test folder")));
    let system: &[&str] = if cfg!(windows) {
        &[r"C:\", r"C:\Windows", r"C:\Windows\System32\drivers", r"C:\Program Files", r"C:\Users"]
    } else {
        &["/", "/usr", "/usr/bin", "/etc", "/etc/hosts", "/dev", "/bin"]
    };
    for path in system {
        assert!(p.has(path.as_bytes()), "{path}");
    }
}

fn sample_tree(root: &Path) -> PathBuf {
    put(root.join("a/one.bin"), 10000);
    put(root.join("a/two.txt"), 5);
    put(root.join("a/deep/three.mp4"), 300_000);
    put(root.join("b/日本語 🌳.txt"), 1234);
    put(root.join("empty.dat"), 0);
    fs::create_dir_all(root.join("nothing here")).unwrap();
    let mut long = root.join("long"); // far beyond 260 characters
    for c in 'a'..'i' {
        long.push(c.to_string().repeat(60));
    }
    put(long.join("end.bin"), 777);
    long
}

#[test]
fn scanning_refreshing_and_removing() {
    const ALL: u64 = 10000 + 5 + 300_000 + 1234 + 777;
    let tmp = temp();
    let root = tmp.path();
    let long = sample_tree(root);
    let scan = scan(root);
    let s = scan.store();
    assert_eq!(scan.state(), State::Done);
    assert_eq!((s.files(0), s.dirs(0), s.size(0)), (6, 3 + 1 + 1 + 8, ALL));
    let a = at(s, &["a"]).unwrap();
    assert_eq!((s.size(a), s.files(a), s.dirs(a)), (310_005, 3, 1));
    let mut end = bytes(root);
    for part in long.strip_prefix(root).unwrap().iter() {
        end = sys::join(&end, part.as_encoded_bytes());
    }
    let end = s.find_path(&sys::join(&end, b"end.bin")).unwrap();
    assert!(s.size(end) == 777 && s.path(end).len() > 400);
    assert!(at(s, &["b", "日本語 🌳.txt"]).is_some());
    assert_eq!(s.find_path(&sys::join(&bytes(root), b"zzz")), None);
    assert_eq!(s.find_path(b"nowhere"), None);
    assert!(s.mtime(a) > 1_600_000_000);

    put(root.join("a/new.bin"), 50000);
    scan.start(a, || {});
    scan.wait();
    assert_eq!(s.size(at(s, &["a"]).unwrap()), 360_005);
    assert_eq!((s.size(0), s.files(0)), (ALL + 50000, 7));

    // Removing an item updates every folder above it.
    s.remove(at(s, &["a", "new.bin"]).unwrap());
    assert_eq!((s.size(0), s.files(0)), (ALL, 6));
    assert_eq!(at(s, &["a", "new.bin"]), None);
    s.remove(a);
    s.remove(a); // twice does nothing
    assert_eq!((s.size(0), s.files(0), s.dirs(0)), (2011, 3, 11));
    s.remove(0); // the top folder stays
    assert!(!s.removed(0));
}

#[test]
fn exclusions_errors_and_cancelling() {
    let tmp = temp();
    let root = tmp.path();
    sample_tree(root);
    let long = String::from_utf8(sys::join(&bytes(root), b"long")).unwrap();
    let e = scan_with(root, Options { excludes: vec!["*.MP4".into(), long], threads: 3 });
    assert_eq!(at(e.store(), &["a", "deep", "three.mp4"]), None);
    assert_eq!(at(e.store(), &["long"]), None);
    assert_eq!(e.excluded.load(Relaxed), 2);
    assert_eq!(e.method(), "3 threads");

    let missing = scan(&root.join("does not exist"));
    assert!(missing.state() == State::Failed && missing.error().contains("does not exist"));

    let c = Scan::new(&bytes(root), Options::default());
    c.start(0, || {});
    c.cancel();
    c.wait();
    assert!(matches!(c.state(), State::Cancelled | State::Done));
}

#[test]
fn a_folder_with_very_many_files() {
    let tmp = temp();
    for i in 0..20_000 {
        fs::write(tmp.path().join(format!("file number {i}.txt")), b"").unwrap();
    }
    let scan = scan(tmp.path());
    let s = scan.store();
    assert_eq!((s.files(0), s.children(0).count()), (20_000, 20_000));
    assert!(at(s, &["file number 19999.txt"]).is_some());
}

#[test]
fn hard_links_count_once() {
    let tmp = temp();
    let root = tmp.path();
    put(root.join("plain.bin"), 100_000);
    fs::hard_link(root.join("plain.bin"), root.join("other name.bin")).unwrap();
    let scan = scan(root);
    let s = scan.store();
    let (plain, other) = (at(s, &["plain.bin"]).unwrap(), at(s, &["other name.bin"]).unwrap());
    assert_eq!(scan.hard_links.load(Relaxed), 1);
    assert_eq!(s.alloc(other), 0); // the shorter path keeps the space
    assert!(s.alloc(plain) >= 100_000 && s.alloc(plain) == s.alloc(0));
    assert_eq!(s.size(0), 200_000);
    assert!(s.flags(other) & flag::HARD_DUP != 0);
}

fn link_dir(to: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd").arg("/c").arg("mklink").arg("/J").args([link, to]).output().unwrap().status.success());
}

#[test]
fn links_are_not_followed() {
    let tmp = temp();
    let root = tmp.path().join("top");
    put(root.join("f.bin"), 100);
    link_dir(&root, &root.join("loop")); // following it would never end
    let s1 = scan(&root);
    let s = s1.store();
    let l = at(s, &["loop"]).unwrap();
    assert!(s.flags(l) & flag::LINK != 0 && s.children(l).count() == 0);
    // But a link that the user picks as the top is.
    link_dir(&root, &tmp.path().join("way in"));
    let picked = Scan::new(&sys::full_path(tmp.path().join("way in").as_os_str()).unwrap(), Options::default());
    picked.start(0, || {});
    picked.wait();
    assert!(at(picked.store(), &["f.bin"]).is_some());
    // Deleting through the link is judged by the real place, the link itself by where it is.
    let real = bytes(&root);
    assert_eq!(sys::real_path(&sys::join(&bytes(tmp.path()), b"way in")), Some(sys::join(&bytes(tmp.path()), b"way in")));
    assert_eq!(sys::real_path(&sys::join(&sys::join(&bytes(tmp.path()), b"way in"), b"f.bin")), Some(sys::join(&real, b"f.bin")));
    fs::remove_dir(root.join("loop")).or_else(|_| fs::remove_file(root.join("loop"))).unwrap();
    fs::remove_dir(tmp.path().join("way in")).or_else(|_| fs::remove_file(tmp.path().join("way in"))).unwrap();
}

#[cfg(windows)]
#[test]
fn compressed_and_sparse_files_use_less_space() {
    use std::process::Command;
    let tmp = temp();
    let root = tmp.path();
    put(root.join("squeezed.bin"), 2 << 20);
    put(root.join("sparse.bin"), 5);
    let ok = |c: &mut Command| assert!(c.output().unwrap().status.success());
    ok(Command::new("compact").arg("/c").arg(root.join("squeezed.bin")));
    ok(Command::new("fsutil").args(["sparse", "setflag"]).arg(root.join("sparse.bin")));
    fs::OpenOptions::new().write(true).open(root.join("sparse.bin")).unwrap().set_len(64 << 20).unwrap();
    let scan = scan(root);
    let s = scan.store();
    let (squeezed, sparse) = (at(s, &["squeezed.bin"]).unwrap(), at(s, &["sparse.bin"]).unwrap());
    assert!(s.alloc(squeezed) < 1 << 20 && s.size(squeezed) == 2 << 20);
    assert!(s.alloc(sparse) < 1 << 20 && s.size(sparse) == 64 << 20);
}

#[cfg(unix)]
#[test]
fn odd_things_on_unix() {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    let tmp = temp();
    let root = tmp.path();
    let f = fs::File::create(root.join("sparse.bin")).unwrap();
    f.set_len(64 << 20).unwrap();
    fs::create_dir(root.join("closed")).unwrap();
    fs::set_permissions(root.join("closed"), fs::Permissions::from_mode(0o000)).unwrap();
    std::os::unix::fs::symlink("/", root.join("way out")).unwrap();
    let odd = root.join(std::ffi::OsStr::from_bytes(b"new\nline \xFF.txt"));
    let has_odd = fs::write(&odd, b"123").is_ok(); // macOS refuses names that are not text
    let scan = scan(root);
    let s = scan.store();
    assert!(s.alloc(at(s, &["sparse.bin"]).unwrap()) < 1 << 20);
    assert!(s.flags(at(s, &["way out"]).unwrap()) & flag::LINK != 0);
    if !rustix::process::geteuid().is_root() {
        assert!(s.flags(at(s, &["closed"]).unwrap()) & flag::DENIED != 0);
        assert_eq!(scan.denied.load(Relaxed), 1);
    }
    if has_odd {
        let n = s.find_child(0, b"new\nline \xFF.txt").unwrap();
        assert_eq!(s.size(n), 3);
        assert!(sys::exists(&s.path(n)));
    }
    fs::set_permissions(root.join("closed"), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn types_ages_owners_duplicates_and_search() {
    let tmp = temp();
    let root = tmp.path();
    put_filled(root.join("x/film.MP4"), 900_000, b'f');
    put_filled(root.join("x/film copy.mp4"), 900_000, b'f');
    put_filled(root.join("y/almost.mp4"), 899_999, b'f');
    let mut differs = vec![b'f'; 900_000];
    differs[899_999] = b'!'; // identical except for the very last byte
    fs::write(root.join("y/same start.bin"), differs).unwrap();
    put_filled(root.join("y/small1.txt"), 20, b's');
    put_filled(root.join("y/small2.txt"), 20, b's');
    let scan = scan(root);
    let s = scan.store();

    let b = analysis::analyze(s, 0, 3, NEVER).unwrap();
    assert_eq!((b.all.files, b.all.size), (6, s.size(0)));
    assert_eq!((b.types[0].ext.as_str(), b.types[0].sum.files), ("mp4", 3));
    assert_eq!(b.categories[Category::Video as usize].files, 3);
    assert_eq!(b.ages[0].1.files, 6);
    assert_eq!(b.top.iter().map(|i| s.size(*i)).collect::<Vec<_>>(), [900_000; 3]);
    assert_eq!(b.categories.iter().map(|c| c.size).sum::<u64>(), b.all.size);

    let p = dupes::Progress::default();
    let d = dupes::find(s, 0, 1, &p, NEVER).unwrap();
    assert_eq!(d.len(), 2);
    assert_eq!((d[0].size, d[0].files.len(), d[0].wasted()), (900_000, 2, 900_000));
    assert_eq!(dupes::find(s, 0, 1000, &p, NEVER).unwrap().len(), 1);
    fs::write(root.join("y/small2.txt"), "changed since the scan").unwrap();
    assert_eq!(dupes::find(s, 0, 1, &p, NEVER).unwrap().len(), 1);

    let count = |q: &str| search::search(s, 0, &Query::parse(q).unwrap(), NEVER).unwrap().len();
    for (q, n) in [
        ("film", 2),
        ("*.mp4", 3),
        ("*.mp4; *.bin", 4),
        ("ext:txt,bin", 3),
        (r"/^small\d/", 2),
        ("size:<1kb type:file", 2),
        ("type:folder", 2),
        ("older:1d", 0),
        ("newer:1d type:file", 6),
        ("FILM size:>1gb", 0),
    ] {
        assert_eq!(count(q), n, "{q}");
    }
    let q = Query::parse("report size:>10mb older:1y type:file").unwrap();
    assert!(q.min_size == 10 << 20 && !q.folders && q.files && q.changed_before < unix_now());
    for bad in ["/([/", "size:>big", "older:soon", "type:elephant", "/((a{999}){999}){999}/"] {
        assert!(Query::parse(bad).is_err(), "{bad}");
    }

    let done = AtomicU64::new(0);
    let owners = analysis::owners(s, 0, &done, NEVER).unwrap();
    assert_eq!(owners.iter().map(|o| o.sum.files).sum::<u64>(), 6);
    assert_eq!(done.load(Relaxed), 6);
    assert!(!owners[0].name.is_empty() && !owners[0].name.starts_with('('));

    let stop: &(dyn Fn() -> bool + Sync) = &|| true;
    assert!(dupes::find(s, 0, 1, &p, stop).is_none());
    assert!(analysis::owners(s, 0, &done, stop).is_none());
}

fn style() -> treemap::Style {
    treemap::Style {
        background: 0xFF000000,
        folder: 0xFF202020,
        folder_alt: 0xFF303030,
        category: [0xFF808080; 8],
        scale: 1.0,
        header_height: 20.0,
        header_depth: 0,
    }
}

#[test]
fn treemap_areas_match_sizes() {
    let tmp = temp();
    for i in 1..=30usize {
        put(tmp.path().join(format!("{}/{i}.bin", i % 5)), i * 5000);
    }
    let scan = scan(tmp.path());
    let s = scan.store();
    let mut st = style();
    let m = treemap::build(s, 0, Metric::Size, 800, 600, &st, NEVER).unwrap();
    let mut area = 0.0;
    for i in &m.items {
        let r = i.r;
        assert!(r.x >= -0.5 && r.y >= -0.5 && r.x + r.w <= 800.5 && r.y + r.h <= 600.5);
        if !i.dir {
            let want = s.size(i.node) as f64 / s.size(0) as f64 * 480_000.0;
            assert!((f64::from(r.w * r.h) - want).abs() < want * 0.01 + 1.0);
            area += r.w * r.h;
        }
    }
    assert!((area - 480_000.0).abs() < 500.0);
    for y in (5..600).step_by(50) {
        for x in (5..800).step_by(50) {
            assert!(!m.hit(x as f32, y as f32).unwrap().dir);
        }
    }
    st.header_depth = 3;
    let m = treemap::build(s, 0, Metric::Files, 800, 600, &st, NEVER).unwrap();
    assert_eq!(m.items.iter().filter(|i| i.header).count(), 5);
    for (w, h) in [(1, 1), (1, 900), (3000, 2)] {
        assert_eq!(treemap::build(s, 0, Metric::Alloc, w, h, &st, NEVER).unwrap().pixels.len(), w * h);
    }
    assert!(treemap::build(s, 0, Metric::Size, 800, 600, &st, &|| true).is_none());
}

#[test]
fn saved_scans_and_comparing() {
    let tmp = temp();
    let (root, out) = (tmp.path().join("in"), tmp.path());
    put(root.join("d/f1.txt"), 100);
    put(root.join("d/f2.txt"), 200);
    put(root.join("g.bin"), 5000);
    let first = scan(&root);
    let file = out.join("a.dcscan");
    snapshot::save(&first, &file).unwrap();
    let back = snapshot::load(&file).unwrap();
    assert_eq!(back.store().totals(0), first.store().totals(0));
    assert_eq!((back.root(), back.finished_at()), (first.root(), first.finished_at()));
    assert!(back.store().find_path(&first.store().path(at(first.store(), &["d", "f2.txt"]).unwrap())).is_some());

    // Damaged files must be refused, never crash.
    let good = fs::read(&file).unwrap();
    for i in 0..400 {
        let mut bad = good.clone();
        if i % 4 == 0 {
            bad.truncate(i * 7919 % good.len());
        } else {
            bad[i * 104_729 % good.len()] ^= (1 + i % 255) as u8;
        }
        fs::write(out.join("bad.dcscan"), bad).unwrap();
        assert!(snapshot::load(&out.join("bad.dcscan")).is_err());
    }
    fs::write(out.join("old.dcscan"), b"DCSCAN01 and more").unwrap();
    assert!(snapshot::load(&out.join("old.dcscan")).err().unwrap().contains("DiskCanopy 1"));
    assert!(snapshot::load(&out.join("missing.dcscan")).is_err());

    put(root.join("g.bin"), 9000);
    put(root.join("brand new.bin"), 10);
    let now = scan(&root);
    let s = now.store();
    let mut c = Comparison::new(now.clone(), back.clone());
    assert_eq!(c.delta(0, Metric::Size), 4010);
    assert_eq!(c.delta(at(s, &["g.bin"]).unwrap(), Metric::Size), 4000);
    assert_eq!(c.old(at(s, &["brand new.bin"]).unwrap()), None);
    assert_eq!(c.delta(at(s, &["brand new.bin"]).unwrap(), Metric::Files), 1);
    assert_eq!(c.delta(at(s, &["d", "f1.txt"]).unwrap(), Metric::Size), 0);

    let hist = out.join("history.tsv");
    history::append(&hist, &back).unwrap();
    fs::write(&hist, [fs::read(&hist).unwrap(), b"rubbish\n1\t2\n".to_vec()].concat()).unwrap();
    history::append(&hist, &now).unwrap();
    let points = history::read(&hist, &now.show_root());
    assert_eq!(points.iter().map(|p| p.size).collect::<Vec<_>>(), [5300, 9310]);
    assert!(history::read(&hist, "Q:\\").is_empty());
}

#[test]
fn reports() {
    let tmp = temp();
    let root = tmp.path().join("in");
    put(root.join("d/f1 & b.txt"), 100);
    put(root.join("d/=cmd, test.txt"), 200);
    put(root.join("g.bin"), 5000);
    let scan = scan(&root);
    let read = |n: &str| fs::read_to_string(tmp.path().join(n)).unwrap();
    for (name, format) in [("r.csv", Format::Csv), ("r.HTML", Format::Html), ("r.xml", Format::Xml), ("r.txt", Format::Text)] {
        let file = tmp.path().join(name);
        assert_eq!(Format::for_file(&file), format);
        let o = report::Options { format, files: true, ..Default::default() };
        report::export_tree(&scan, 0, &o, &file).unwrap();
        assert!(read(name).contains("g.bin"));
    }
    assert!(read("r.HTML").contains("f1 &amp; b.txt"));
    assert_eq!(read("r.xml").matches("</folder>").count(), 2);
    let sep = char::from(sys::SEP);
    assert!(read("r.csv").contains(&format!("\"{}{sep}d{sep}=cmd, test.txt\",200,", scan.show_root())));
    let o = report::Options { max_depth: Some(0), ..Default::default() };
    report::export_tree(&scan, 0, &o, &tmp.path().join("top.csv")).unwrap();
    assert_eq!(read("top.csv").lines().count(), 2);
    assert!(report::export_tree(&scan, 0, &o, &tmp.path().join("no such folder/r.csv")).is_err());

    let t = Table {
        title: "Files <all>".into(),
        header: vec!["Name".into(), "Size".into()],
        rows: vec![vec!["=1+1".into(), "5".into()], vec!["a \"b\", c".into(), "6".into()]],
    };
    assert_eq!(report::table_text(&t), "Name\tSize\r\n=1+1\t5\r\na \"b\", c\t6\r\n");
    for name in ["t.csv", "t.html", "t.xml", "t.txt"] {
        report::export_table(&t, &tmp.path().join(name)).unwrap();
    }
    assert_eq!(read("t.csv"), "\u{FEFF}Name,Size\r\n'=1+1,5\r\n\"a \"\"b\"\", c\",6\r\n");
    assert!(read("t.html").contains("<h1>Files &lt;all&gt;</h1>"));
    assert_eq!(fs::read_dir(tmp.path()).unwrap().filter(|f| f.as_ref().unwrap().path().extension() == Some("part".as_ref())).count(), 0);
}
