//! Finds files with exactly the same content.
use std::cmp::Reverse;
use std::collections::HashMap;
use std::io::Read;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering::Relaxed};

use sha2::{Digest, Sha256};

use super::Cancel;
use super::analysis::{in_parallel, threads};
use super::store::{Store, flag};
use crate::sys;

#[derive(Debug, Clone)]
pub struct Group {
    pub size: u64,
    pub files: Vec<u32>,
}

impl Group {
    pub fn wasted(&self) -> u64 {
        self.size * (self.files.len() as u64 - 1)
    }
}

#[derive(Default)]
pub struct Progress {
    pub bytes_done: AtomicU64,
    pub bytes_total: AtomicU64,
    /// 1 grouping by size, 2 comparing starts, 3 comparing whole files
    pub stage: AtomicU8,
}

const HEAD: u64 = 64 * 1024;

/// Files of the same size are compared by their first 64 KB, and what is left by the SHA-256 of the
/// whole content. Online-only files are never opened. None when cancelled.
pub fn find(s: &Store, dir: u32, min_size: u64, progress: &Progress, cancel: Cancel) -> Option<Vec<Group>> {
    progress.stage.store(1, Relaxed);
    let mut files = Vec::new();
    let mut tick = 0u32;
    let finished = s.walk(dir, |i| {
        tick = tick.wrapping_add(1);
        if tick & 0x3FFF == 0 && cancel() {
            return false;
        }
        let skip = flag::DIR | flag::HARD_DUP | flag::CLOUD | flag::LINK;
        if s.flags(i) & skip == 0 && s.size(i) >= min_size.max(1) {
            files.push((Reverse(s.size(i)), i));
        }
        true
    });
    if !finished {
        return None;
    }
    files.sort_unstable();
    let mut groups: Vec<Group> = files
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|g| g.len() > 1)
        .map(|g| Group { size: g[0].0.0, files: g.iter().map(|f| f.1).collect() })
        .collect();

    groups = split_by_content(s, groups, HEAD, 2, progress, cancel)?;
    let (large, small): (Vec<_>, Vec<_>) = groups.into_iter().partition(|g| g.size > HEAD);
    groups = split_by_content(s, large, u64::MAX, 3, progress, cancel)?;
    groups.extend(small); // these were already compared completely
    groups.sort_by_key(|g| (Reverse(g.wasted()), g.files[0]));
    Some(groups)
}

fn split_by_content(s: &Store, groups: Vec<Group>, limit: u64, stage: u8, progress: &Progress, cancel: Cancel) -> Option<Vec<Group>> {
    let jobs: Vec<(usize, u32)> = groups.iter().enumerate().flat_map(|(g, x)| x.files.iter().map(move |f| (g, *f))).collect();
    progress.bytes_done.store(0, Relaxed);
    progress.bytes_total.store(jobs.iter().map(|(g, _)| groups[*g].size.min(limit)).sum(), Relaxed);
    progress.stage.store(stage, Relaxed);
    let next = AtomicUsize::new(0);
    let work = || {
        sys::lower_priority(); // hashing gigabytes must not make the rest of the computer feel slow
        let mut buf = vec![0u8; limit.min(1 << 20) as usize];
        let mut out = Vec::new();
        while let Some((g, f)) = jobs.get(next.fetch_add(1, Relaxed)) {
            if cancel() {
                break;
            }
            if let Some(d) = digest(&s.path(*f), groups[*g].size, limit, &mut buf, progress, cancel) {
                out.push((*g, *f, d));
            }
        }
        out
    };
    let mut same: HashMap<(usize, [u8; 32]), Vec<u32>> = HashMap::new();
    for (g, f, d) in in_parallel(threads(2, 6), work).into_iter().flatten() {
        same.entry((g, d)).or_default().push(f);
    }
    if cancel() {
        return None;
    }
    let settled = same.into_iter().filter(|(_, files)| files.len() > 1).map(|((g, _), mut files)| {
        files.sort_unstable();
        Group { size: groups[g].size, files }
    });
    Some(settled.collect())
}

/// None if the file cannot be read or changed its size since the scan.
fn digest(path: &[u8], size: u64, limit: u64, buf: &mut [u8], progress: &Progress, cancel: Cancel) -> Option<[u8; 32]> {
    let mut file = sys::open_to_compare(path).ok()?;
    if file.metadata().ok()?.len() != size {
        return None;
    }
    let mut hash = Sha256::new();
    let mut left = size.min(limit);
    while left > 0 {
        if cancel() {
            return None;
        }
        let want = left.min(buf.len() as u64) as usize;
        let got = file.read(&mut buf[..want]).ok().filter(|n| *n > 0)?;
        hash.update(&buf[..got]);
        progress.bytes_done.fetch_add(got as u64, Relaxed);
        left -= got as u64;
    }
    Some(hash.finalize().into())
}
