//! A window without a window: the app with a fake outside world and a made-up drive.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use diskcanopy::core::history;
use diskcanopy::core::scan::{Options, Scan};
use diskcanopy::core::store::{NewNode, Store, Totals, flag};
use diskcanopy::core::text::unix_now;
use diskcanopy::sys::{self, Volume};
use diskcanopy::ui::app::*;
use diskcanopy::ui::canvas::Canvas;
use diskcanopy::ui::input::{Key, Mods, Press};
use diskcanopy::ui::text::Fonts;

/// What the app asked the outside world to do.
#[derive(Default)]
pub struct Log {
    pub outside: Vec<(Outside, Vec<u8>)>,
    pub removed: Vec<(Vec<Vec<u8>>, bool)>,
    pub clipboard: String,
    /// The answer to the next file dialog.
    pub answer: Option<PathBuf>,
    pub asked: Vec<String>,
}

pub struct FakeHost {
    pub log: Arc<Mutex<Log>>,
    /// Deleting is only simulated, and only inside this folder.
    pub may_delete_in: Option<PathBuf>,
}

fn demo_volumes() -> Vec<Volume> {
    vec![volume("Example", 500, 165), volume("Backup", 2000, 90)]
}

fn volume(label: &str, total: u64, free: u64) -> Volume {
    let root = if label == "Example" {
        demo_root()
    } else if cfg!(windows) {
        b"E:\\".to_vec()
    } else {
        b"/media/backup".to_vec()
    };
    Volume { root, label: label.into(), file_system: "NTFS".into(), total: total << 30, free: free << 30, remote: false }
}

impl Host for FakeHost {
    fn outside(&self) -> Opener {
        let log = self.log.clone();
        Arc::new(move |what, path| {
            log.lock().unwrap().outside.push((what, path.to_vec()));
            Ok(())
        })
    }
    fn properties(&self, _: &[u8]) {}
    fn shell_menu(&self, _: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn explorer_menu_installed(&self) -> bool {
        false
    }
    fn set_explorer_menu(&self, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn copy(&self, text: String) -> Result<(), String> {
        self.log.lock().unwrap().clipboard = text;
        Ok(())
    }
    fn paste(&self) -> Option<String> {
        Some(self.log.lock().unwrap().clipboard.clone())
    }
    fn ask_path(&self, ask: AskPath, post: Post, then: Then) {
        let mut log = self.log.lock().unwrap();
        log.asked.push(ask.title.into());
        if let Some(p) = log.answer.take() {
            post.call(move |a| then(a, p));
        }
    }
    fn remover(&self) -> Remover {
        let (log, inside) = (self.log.clone(), self.may_delete_in.clone());
        Arc::new(move |paths, permanent| {
            log.lock().unwrap().removed.push((paths.to_vec(), permanent));
            let Some(inside) = &inside else { return Err("not allowed in this test".into()) };
            for p in paths {
                let p = sys::io_path(p);
                assert!(p.starts_with(sys::io_path(&sys::path_bytes(inside.as_os_str()))), "{} is outside the test folder", p.display());
                if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) }.map_err(|e| e.to_string())?;
            }
            Ok(())
        })
    }
    fn volumes(&self) -> fn() -> Vec<Volume> {
        demo_volumes
    }
}

pub struct Ui {
    pub app: App,
    pub g: Canvas,
    pub log: Arc<Mutex<Log>>,
    pub data: tempfile::TempDir,
}

pub const MOD: Mods = Mods { command: true, shift: false, alt: false };
pub const SHIFT: Mods = Mods { command: false, shift: true, alt: false };

impl Ui {
    pub fn new() -> Ui {
        Self::deleting_in(None)
    }

    pub fn deleting_in(folder: Option<&Path>) -> Ui {
        let data = tempfile::tempdir().unwrap();
        let log = Arc::new(Mutex::new(Log::default()));
        let host = FakeHost { log: log.clone(), may_delete_in: folder.map(Path::to_owned) };
        let app = App::new(Box::new(host), data.path().to_owned(), true, Arc::new(|| {}));
        let g = Canvas::new(Fonts::new(1.0).expect("the test computer has fonts"), 1320, 840, 1.0);
        let mut ui = Ui { app, g, log, data };
        ui.settle();
        ui
    }

    /// Lets everything in the background finish, and draws.
    pub fn settle(&mut self) {
        let end = Instant::now() + Duration::from_secs(60);
        let mut quiet = 0;
        while quiet < 3 {
            assert!(Instant::now() < end, "the app is still busy after a minute");
            self.app.pump();
            self.app.tick(Instant::now(), true);
            self.app.paint(&mut self.g);
            let busy = self.app.jobs_running() > 0
                || self.app.removing
                || self.app.search_due.is_some()
                || self.app.scans.iter().any(|e| e.scan.running());
            quiet = if busy || self.app.animating { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn place(&self, id: Id) -> Option<(f32, f32)> {
        self.app.hots.iter().rev().find(|h| h.id == id).map(|h| h.r.center())
    }
    pub fn press(&mut self, id: Id, how: Press) {
        let (x, y) = self.place(id).unwrap_or_else(|| panic!("{id:?} is not on the screen"));
        self.app.mouse_move(&self.g, x, y);
        self.app.press(x, y, how);
        self.app.release();
        self.settle();
    }
    pub fn click(&mut self, id: Id) {
        self.press(id, Press::Once);
    }
    pub fn key(&mut self, key: Key) {
        self.app.key(key);
        self.settle();
    }
    pub fn key_with(&mut self, mods: Mods, key: Key) {
        self.app.mods = mods;
        self.key(key);
        self.app.mods = Mods::default();
    }
    pub fn type_text(&mut self, text: &str) {
        self.app.text(text);
        self.settle();
    }
    /// Chooses an item of the open menu by its text.
    pub fn choose(&mut self, label: &str) {
        let Some(diskcanopy::ui::overlay::Overlay::Menu(m)) = &self.app.overlay else { panic!("no menu is open") };
        let labels: Vec<_> = m.items.iter().map(|i| i.label.clone()).collect();
        let i = labels.iter().position(|l| l.starts_with(label)).unwrap_or_else(|| panic!("{label} is not in {labels:?}"));
        self.click(Id::MenuItem(i));
    }

    pub fn store(&self) -> Arc<Scan> {
        self.app.current_scan().unwrap()
    }
    pub fn select_path(&mut self, path: &[u8]) {
        let node = self.store().store().find_path(path).unwrap_or_else(|| panic!("{} is not in the scan", String::from_utf8_lossy(path)));
        let scan = self.app.sel.unwrap().scan;
        self.app.go_to(Ref { scan, node });
        self.settle();
    }
    pub fn selected_name(&self) -> String {
        self.store().store().show_name(self.app.sel.unwrap().node).into_owned()
    }

    pub fn resize(&mut self, w: usize, h: usize, scale: f32) {
        self.g.resize((w as f32 * scale) as usize, (h as f32 * scale) as usize, scale);
        self.settle();
    }

    /// Writes a picture when `DISKCANOPY_SHOTS` names a folder.
    pub fn shot(&mut self, name: &str) {
        let Some(dir) = std::env::var_os("DISKCANOPY_SHOTS") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        self.app.paint(&mut self.g);
        let file = std::fs::File::create(Path::new(&dir).join(format!("{name}.png"))).unwrap();
        let mut e = png::Encoder::new(std::io::BufWriter::new(file), self.g.width as u32, self.g.height as u32);
        e.set_color(png::ColorType::Rgb);
        let bytes: Vec<u8> = self.g.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        e.write_header().unwrap().write_image_data(&bytes).unwrap();
    }

    /// Shows the made-up drive with a year of history.
    pub fn demo(&mut self) {
        let file = self.data.path().join("history.tsv");
        for i in (0..12).rev() {
            let past = demo_scan(1.0 - f64::from(i) * 0.035 + f64::from(i % 3) * 0.02, i * 30 * 86_400);
            history::append(&file, &past).unwrap();
        }
        self.app.add_scan(demo_scan(1.0, 0), false);
        self.settle();
    }
}

pub fn demo_root() -> Vec<u8> {
    if cfg!(windows) { b"D:\\".to_vec() } else { b"/".to_vec() }
}

pub fn demo_path(path: &str) -> Vec<u8> {
    sys::join(&demo_root(), path.replace('/', std::str::from_utf8(&[sys::SEP]).unwrap()).as_bytes())
}

/// Folder, file name patterns, number of files, GB together, days since the newest change.
const FOLDERS: &[(&str, &str, u32, f64, u32)] = &[
    ("Videos/Holidays", "beach-#.mp4|mountains-#.mp4|city-walk-#.mov", 26, 61.0, 40),
    ("Videos/Movies", "film-#.mkv", 14, 48.0, 200),
    ("Videos/Screen recordings", "recording-#.mp4", 38, 17.0, 3),
    ("Games/Star Harbor/data", "pack-#.pak|sounds-#.bank|level-#.bin", 60, 52.0, 90),
    ("Games/Pixel Farm", "assets-#.pak|game-#.dll", 24, 9.0, 400),
    ("Photos/2024", "IMG_#.jpg|IMG_#.heic", 900, 14.0, 750),
    ("Photos/2025", "IMG_#.jpg|RAW_#.dng", 1400, 23.0, 360),
    ("Photos/2026", "IMG_#.jpg|RAW_#.dng", 1100, 19.0, 5),
    ("Music/Albums", "track-#.flac|track-#.mp3", 700, 12.0, 500),
    ("Documents/University", "lecture-#.pdf|notes-#.docx|slides-#.pptx", 420, 4.2, 2),
    ("Documents/صور العائلة", "رحلة-#.jpg|ملاحظات-#.docx", 90, 2.6, 30),
    ("Documents/Work", "report-#.docx|budget-#.xlsx|scan-#.pdf", 260, 1.9, 12),
    ("Projects/robot-arm/src", "motor-#.cpp|motor-#.h|control-#.py", 340, 0.2, 1),
    ("Projects/robot-arm/build", "part-#.obj|debug-#.pdb|robot-#.exe", 130, 6.5, 1),
    ("Projects/website/node_modules", "module-#.js|types-#.ts|map-#.json", 2600, 2.1, 60),
    ("Backups", "backup-#.zip|system-#.iso|phone-#.7z", 9, 44.0, 120),
    ("Downloads", "setup-#.exe|archive-#.zip|paper-#.pdf|clip-#.mp4", 150, 21.0, 1),
];

/// A made-up drive, so pictures never show anyone's real files.
pub fn demo_scan(growth: f64, seconds_ago: u32) -> Arc<Scan> {
    let scan = Scan::new(&demo_root(), Options::default());
    scan.set_volume(volume("Example", 500, 165));
    let mut seed = 7u32;
    fill(scan.store(), 0, "", growth, &mut seed);
    scan.mark_loaded("example data", unix_now() - seconds_ago, 420);
    scan
}

fn random(seed: &mut u32) -> f64 {
    *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
    f64::from(*seed >> 8 & 0xFFFF) / 65536.0
}

fn fill(s: &Store, dir: u32, at: &str, growth: f64, seed: &mut u32) {
    let mut subs: Vec<&str> = Vec::new();
    for f in FOLDERS {
        let rest = if at.is_empty() { Some(f.0) } else { f.0.strip_prefix(at).and_then(|r| r.strip_prefix('/')) };
        if let Some(sub) = rest.and_then(|r| r.split('/').next()).filter(|s| !subs.contains(s)) {
            subs.push(sub);
        }
    }
    let now = unix_now();
    let (mut nodes, mut names) = (Vec::new(), Vec::new());
    let mut add = |name: &str, node: NewNode| {
        nodes.push(NewNode { name_start: names.len() as u32, name_len: name.len() as u16, ..node });
        names.extend_from_slice(name.as_bytes());
    };
    let mut total = Totals::default();
    let mut newest = 0;
    for sub in &subs {
        add(sub, NewNode { flags: flag::DIR, ..NewNode::default() });
        total.dirs += 1;
    }
    if let Some((_, patterns, count, gb, days)) = FOLDERS.iter().find(|f| f.0 == at) {
        let patterns: Vec<&str> = patterns.split('|').collect();
        let weights: Vec<f64> = (0..*count).map(|_| 0.15 + random(seed).powi(3)).collect();
        let sum: f64 = weights.iter().sum();
        for (i, w) in weights.iter().enumerate() {
            let pattern = patterns[(random(seed) * patterns.len() as f64) as usize];
            let size = (gb * growth * w / sum * f64::from(1 << 30)) as u64;
            let age = (f64::from(*days) + random(seed) * random(seed) * 500.0) * 86_400.0;
            let mtime = now - age as u32;
            let alloc = size.next_multiple_of(4096);
            add(&pattern.replace('#', &(i + 1).to_string()), NewNode { size, alloc, mtime, ..NewNode::default() });
            total.size += size;
            total.alloc += alloc;
            total.files += 1;
            newest = newest.max(mtime);
        }
    }
    if nodes.is_empty() {
        return;
    }
    let first = s.add(dir, &nodes, names.into()).unwrap();
    s.add_totals(dir, total, newest);
    for (i, sub) in subs.iter().enumerate() {
        let path = if at.is_empty() { (*sub).to_owned() } else { format!("{at}/{sub}") };
        fill(s, first + i as u32, &path, growth, seed);
    }
}
