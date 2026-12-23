//! File types, ages, largest files and owners.
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::Cancel;
use super::store::Store;
use super::text::{extension, lower, show, unix_now};
use crate::sys;

/// What sizes and shares are measured in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Metric {
    #[default]
    Size,
    Alloc,
    Files,
}

impl Metric {
    pub const ALL: [Metric; 3] = [Metric::Size, Metric::Alloc, Metric::Files];

    pub fn of(self, s: &Store, i: u32) -> u64 {
        match self {
            Metric::Size => s.size(i),
            Metric::Alloc => s.alloc(i),
            Metric::Files => u64::from(if s.is_dir(i) { s.files(i) } else { 1 }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Video,
    Image,
    Audio,
    Document,
    Archive,
    Code,
    Program,
    Other,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Video,
        Category::Image,
        Category::Audio,
        Category::Document,
        Category::Archive,
        Category::Code,
        Category::Program,
        Category::Other,
    ];

    pub fn name(self) -> &'static str {
        ["Video", "Images", "Audio", "Documents", "Archives", "Code", "Programs", "Other"][self as usize]
    }

    pub fn of_extension(ext: &[u8]) -> Category {
        static MAP: OnceLock<HashMap<&'static [u8], Category>> = OnceLock::new();
        let map = MAP.get_or_init(|| EXTENSIONS.iter().flat_map(|(c, list)| list.split_whitespace().map(|e| (e.as_bytes(), *c))).collect());
        let mut buf = [0u8; 24];
        let Some(low) = buf.get_mut(..ext.len()) else { return Category::Other };
        low.copy_from_slice(ext);
        low.make_ascii_lowercase();
        map.get(&*low).copied().unwrap_or(Category::Other)
    }

    pub fn of_file(name: &[u8]) -> Category {
        Category::of_extension(extension(name))
    }
}

const EXTENSIONS: [(Category, &str); 7] = [
    (Category::Video, "mp4 mkv avi mov wmv flv webm m4v mpg mpeg m2ts vob 3gp ogv mts rmvb asf bik bk2"),
    (
        Category::Image,
        "jpg jpeg png gif bmp tif tiff webp heic heif svg ico icns raw cr2 cr3 nef arw dng psd ai eps xcf dds tga hdr exr avif \
         jxl kra clip",
    ),
    (Category::Audio, "mp3 wav flac aac ogg m4a wma opus aiff aif mid midi ape alac wem bnk fsb flp als"),
    (
        Category::Document,
        "pdf doc docx xls xlsx ppt pptx odt ods odp rtf txt md epub mobi azw3 djvu csv tsv one tex pages numbers log vsdx accdb \
         mdb pub xps pst ost eml msg",
    ),
    (
        Category::Archive,
        "zip rar 7z tar gz bz2 xz zst lz4 lzma cab iso img vhd vhdx vmdk vdi qcow2 wim esd tgz jar apk deb rpm pak dmg ova bak \
         nupkg whl asar rpf arc",
    ),
    (
        Category::Code,
        "c h cpp hpp cc cxx cs java kt js mjs cjs ts tsx jsx py pyc pyi ipynb go rs rb php swift lua sh ps1 bat cmd html htm css \
         scss less json xml yaml yml toml ini cfg conf sql vue svelte r m mm asm s dart lib obj o a pdb idb pch ilk map wasm \
         rlib rmeta",
    ),
    (
        Category::Program,
        "exe dll sys msi msix appx com scr drv ocx cpl mui efi so dylib winmd node bin dat pck uasset ucas utoc bundle assets mun \
         cat manifest appimage",
    ),
];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Sum {
    pub size: u64,
    pub alloc: u64,
    pub files: u64,
}

impl Sum {
    pub fn add(&mut self, size: u64, alloc: u64) {
        self.size += size;
        self.alloc += alloc;
        self.files += 1;
    }
    fn merge(&mut self, o: &Sum) {
        self.size += o.size;
        self.alloc += o.alloc;
        self.files += o.files;
    }
    pub fn get(&self, m: Metric) -> u64 {
        match m {
            Metric::Size => self.size,
            Metric::Alloc => self.alloc,
            Metric::Files => self.files,
        }
    }
}

pub struct TypeRow {
    /// Lower case, empty = no extension.
    pub ext: String,
    pub category: Category,
    pub sum: Sum,
}

const AGES: [(&str, u32); 9] = [
    ("Today", 1),
    ("Past week", 7),
    ("Past month", 30),
    ("Past 3 months", 91),
    ("Past 6 months", 182),
    ("Past year", 365),
    ("1 – 2 years", 730),
    ("2 – 5 years", 1826),
    ("Over 5 years", u32::MAX),
];

#[derive(Default)]
pub struct Breakdown {
    /// Largest first.
    pub types: Vec<TypeRow>,
    pub categories: [Sum; 8],
    /// Newest first, by last change.
    pub ages: Vec<(&'static str, Sum)>,
    /// Largest files.
    pub top: Vec<u32>,
    pub all: Sum,
}

/// None when cancelled.
pub fn analyze(s: &Store, dir: u32, top_count: usize, cancel: Cancel) -> Option<Breakdown> {
    let mut out = Breakdown { ages: AGES.iter().map(|(label, _)| (*label, Sum::default())).collect(), ..Breakdown::default() };
    let now = unix_now();
    let mut index: HashMap<Vec<u8>, usize> = HashMap::with_capacity(4096);
    let mut top = BinaryHeap::with_capacity(top_count + 1);
    let mut key = Vec::new();
    let mut tick = 0u32;
    let finished = s.walk(dir, |i| {
        tick = tick.wrapping_add(1);
        if tick & 0x3FFF == 0 && cancel() {
            return false;
        }
        if s.is_dir(i) {
            return true;
        }
        let (size, alloc) = (s.size(i), s.alloc(i));
        key.clear();
        key.extend_from_slice(extension(s.name(i)));
        key.make_ascii_lowercase();
        let at = match index.get(&key) {
            Some(at) => *at,
            None => {
                let ext = lower(&show(&key));
                out.types.push(TypeRow { ext, category: Category::of_extension(&key), sum: Sum::default() });
                index.insert(key.clone(), out.types.len() - 1);
                out.types.len() - 1
            }
        };
        let row = &mut out.types[at];
        row.sum.add(size, alloc);
        out.categories[row.category as usize].add(size, alloc);
        out.all.add(size, alloc);

        let days = now.saturating_sub(s.mtime(i)) / 86400;
        let age = AGES.iter().position(|(_, limit)| days < *limit).unwrap_or(AGES.len() - 1);
        out.ages[age].1.add(size, alloc);

        top.push(Reverse((size, Reverse(i))));
        if top.len() > top_count {
            top.pop();
        }
        true
    });
    if !finished {
        return None;
    }
    out.top = top.into_sorted_vec().into_iter().map(|Reverse((_, Reverse(i)))| i).collect();
    out.types.sort_by_key(|t| Reverse(t.sum.size));
    Some(out)
}

pub struct OwnerRow {
    pub name: String,
    pub sum: Sum,
}

/// Reads who owns every file below `dir`. `done` counts finished files. None when cancelled.
pub fn owners(s: &Store, dir: u32, done: &AtomicU64, cancel: Cancel) -> Option<Vec<OwnerRow>> {
    const STEP: usize = 256;
    let files = files_below(s, dir, cancel)?;
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let work = || {
        let mut found: HashMap<Vec<u8>, Sum> = HashMap::new();
        while !stop.load(Relaxed) {
            let from = next.fetch_add(STEP, Relaxed);
            if from >= files.len() {
                break;
            }
            if cancel() {
                stop.store(true, Relaxed);
                break;
            }
            let part = &files[from..files.len().min(from + STEP)];
            for i in part {
                let key = sys::owner_id(&s.path(*i)).unwrap_or_default();
                found.entry(key).or_default().add(s.size(*i), s.alloc(*i));
            }
            done.fetch_add(part.len() as u64, Relaxed);
        }
        found
    };
    let mut all: HashMap<Vec<u8>, Sum> = HashMap::new();
    for part in in_parallel(threads(1, 8), work) {
        for (k, v) in part {
            all.entry(k).or_default().merge(&v);
        }
    }
    if stop.load(Relaxed) {
        return None;
    }
    let name = |k: &[u8]| if k.is_empty() { "(could not be read)".into() } else { sys::owner_name(k) };
    let mut rows: Vec<OwnerRow> = all.into_iter().map(|(k, sum)| OwnerRow { name: name(&k), sum }).collect();
    rows.sort_by_key(|r| Reverse(r.sum.size));
    Some(rows)
}

fn files_below(s: &Store, dir: u32, cancel: Cancel) -> Option<Vec<u32>> {
    let mut files = Vec::new();
    let mut tick = 0u32;
    s.walk(dir, |i| {
        if !s.is_dir(i) {
            files.push(i);
        }
        tick = tick.wrapping_add(1);
        tick & 0xFFFF != 0 || !cancel()
    })
    .then_some(files)
}

/// The number of processor cores divided by `share`, between 2 and `most`.
pub(super) fn threads(share: usize, most: usize) -> usize {
    (std::thread::available_parallelism().map_or(2, usize::from) / share).clamp(2, most)
}

/// Runs the same work on several threads and collects what each of them returns.
pub(super) fn in_parallel<T: Send>(threads: usize, work: impl Fn() -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let pool: Vec<_> = (0..threads).map(|_| scope.spawn(&work)).collect();
        pool.into_iter().map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}
