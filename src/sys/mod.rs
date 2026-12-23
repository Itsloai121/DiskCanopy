//! Everything that differs between systems. This is the only place where unsafe code is allowed:
//! each unsafe block is one call into the operating system with checked arguments.
//!
//! Paths are bytes: UTF-8 on every system, plus whatever odd names the disk contains.
use std::path::PathBuf;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(any(windows, test))]
mod wtf8;

/// One thing in a folder.
pub struct Entry<'a> {
    pub name: &'a [u8],
    pub dir: bool,
    /// Must not be followed: a link, a junction or the start of another drive.
    pub link: bool,
    /// Online-only.
    pub cloud: bool,
    pub size: u64,
    pub alloc: u64,
    pub mtime: u32,
    /// The same for all names of one file; 0 when there is only one name.
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListError {
    Denied,
    Gone,
    Other(String),
}

#[derive(Clone, Default, Debug)]
pub struct Volume {
    pub root: Vec<u8>,
    pub label: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
    pub remote: bool,
}

/// Puts a name behind a folder path.
pub fn join(dir: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = dir.to_vec();
    if out.last() != Some(&SEP) {
        out.push(SEP);
    }
    out.extend_from_slice(name);
    out
}

/// The path with every link in its folders resolved, but not the last part: deleting a link must
/// be judged by where the link is.
pub fn real_path(path: &[u8]) -> Option<Vec<u8>> {
    let cut = path.iter().rposition(|c| *c == SEP)?;
    let (dir, name) = (&path[..=cut], &path[cut + 1..]);
    let real = std::fs::canonicalize(io_path(dir)).ok()?;
    Some(join(&full_path(real.as_os_str())?, name))
}

pub fn exists(path: &[u8]) -> bool {
    std::fs::symlink_metadata(io_path(path)).is_ok()
}

/// Where the settings and the history are kept.
pub fn data_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("DiskCanopy"))
}

fn clamp_time(seconds: i64) -> u32 {
    seconds.clamp(0, i64::from(u32::MAX - 1)) as u32
}
