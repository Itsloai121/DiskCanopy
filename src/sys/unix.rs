//! What Linux and macOS have in common.
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rustix::fs::{AtFlags, CWD, Dir, FileType, Mode, OFlags, openat, statat};
use rustix::io::Errno;

#[cfg(target_os = "linux")]
use super::linux as os;
#[cfg(target_os = "macos")]
use super::macos as os;
use super::{Entry, ListError, clamp_time};

pub use os::{FILE_MANAGER, is_rotational, lower_priority, open, open_terminal, protected, reveal, volume_of, volumes};

pub const SEP: u8 = b'/';
pub const TRASH: &str = "Trash";

// ---- Paths -------------------------------------------------------------------------------------

pub fn io_path(path: &[u8]) -> PathBuf {
    OsStr::from_bytes(path).into()
}

pub fn path_bytes(path: &OsStr) -> Vec<u8> {
    path.as_bytes().to_vec()
}

/// Turns what a user typed into a full path. None for an empty text.
pub fn full_path(path: &OsStr) -> Option<Vec<u8>> {
    let mut full = std::path::absolute(Path::new(path)).ok()?;
    if full.components().any(|c| c == Component::ParentDir) {
        // A folder that isn't there can't be looked up, so ".." is worked out from the text.
        full = full.canonicalize().unwrap_or_else(|_| {
            let mut plain = PathBuf::new();
            for part in full.components() {
                if part == Component::ParentDir {
                    plain.pop();
                } else {
                    plain.push(part);
                }
            }
            plain
        });
    }
    let mut p = OsString::from(full).into_vec();
    while p.len() > 1 && p.last() == Some(&SEP) {
        p.pop();
    }
    Some(p)
}

pub(super) fn home() -> Option<PathBuf> {
    std::env::home_dir().filter(|h| h.is_absolute())
}

pub(super) fn config_dir() -> Option<PathBuf> {
    os::config_dir()
}

// ---- Listing folders ---------------------------------------------------------------------------

pub fn prepare_scan() {}

fn list_error(e: Errno) -> ListError {
    match e {
        Errno::ACCESS | Errno::PERM => ListError::Denied,
        Errno::NOENT | Errno::NOTDIR | Errno::LOOP => ListError::Gone,
        e => ListError::Other(io::Error::from(e).to_string()),
    }
}

pub struct Lister {
    borders: os::Borders,
}

impl Lister {
    pub fn new(root: &[u8]) -> Self {
        Lister { borders: os::Borders::new(root) }
    }

    /// Calls `add` for everything in the folder until it returns false.
    pub fn list(&mut self, path: &[u8], root: bool, add: &mut dyn FnMut(&Entry) -> bool) -> Result<(), ListError> {
        // The scan root may itself be a link the user picked on purpose, so only that one is followed.
        let link = if root { OFlags::empty() } else { OFlags::NOFOLLOW };
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | link;
        let folder = openat(CWD, path, flags, Mode::empty()).map_err(list_error)?;
        let mut dir = Dir::read_from(&folder).map_err(list_error)?;
        while let Some(entry) = dir.read() {
            let entry = entry.map_err(list_error)?;
            let name = entry.file_name().to_bytes();
            if name == b"." || name == b".." {
                continue;
            }
            let Ok(s) = statat(&folder, entry.file_name(), AtFlags::SYMLINK_NOFOLLOW) else { continue }; // just deleted
            let kind = FileType::from_raw_mode(s.st_mode);
            let is_dir = kind == FileType::Directory;
            #[allow(clippy::unnecessary_cast)] // these types differ between systems
            let (dev, ino, links, blocks, mtime) =
                (s.st_dev as u64, s.st_ino as u64, s.st_nlink as u64, s.st_blocks as u64, s.st_mtime as i64);
            let more = add(&Entry {
                name,
                dir: is_dir,
                link: kind == FileType::Symlink || is_dir && self.borders.crossed(path, name, dev),
                cloud: os::is_online_only(&s),
                size: if kind == FileType::RegularFile { s.st_size.max(0) as u64 } else { 0 },
                alloc: blocks * 512, // always in this unit, whatever the disk uses
                mtime: clamp_time(mtime),
                id: if links > 1 && !is_dir { ino ^ dev.wrapping_mul(0x9E37_79B9_7F4A_7C15) } else { 0 },
            });
            if !more {
                break;
            }
        }
        Ok(())
    }
}

// ---- Reading files and owners ------------------------------------------------------------------

/// Never follows a link that took the place of the file, and never waits on a pipe.
pub fn open_to_compare(path: &[u8]) -> io::Result<File> {
    OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(io_path(path))
}

pub fn owner_id(path: &[u8]) -> Option<Vec<u8>> {
    Some(statat(CWD, path, AtFlags::SYMLINK_NOFOLLOW).ok()?.st_uid.to_ne_bytes().to_vec())
}

pub fn owner_name(id: &[u8]) -> String {
    let Ok(id) = id.try_into().map(u32::from_ne_bytes) else { return String::new() };
    let mut buf = vec![0u8; 1024];
    loop {
        let mut found = std::ptr::null_mut();
        // SAFETY: the texts of `entry` point into `buf`, whose real length is passed along; both
        // live until the name has been copied. `found` is null when there is no such account.
        unsafe {
            let mut entry: libc::passwd = std::mem::zeroed();
            let r = libc::getpwuid_r(id, &mut entry, buf.as_mut_ptr().cast(), buf.len(), &mut found);
            if r == libc::ERANGE && buf.len() < 1 << 20 {
                buf.resize(buf.len() * 4, 0);
                continue;
            }
            if r == 0 && !found.is_null() && !entry.pw_name.is_null() {
                return std::ffi::CStr::from_ptr(entry.pw_name).to_string_lossy().into_owned();
            }
        }
        return format!("user {id}");
    }
}

// ---- Deleting ----------------------------------------------------------------------------------

/// Moves to the trash, or deletes for good. Callers check what is really gone. Mounted drives are
/// safe because [`protected`] contains every mount point.
pub fn remove(paths: &[Vec<u8>], permanent: bool, _window: isize) -> Result<(), String> {
    let mut result = Ok(());
    for p in paths {
        let done = if permanent { remove_for_good(&io_path(p)).map_err(|e| e.to_string()) } else { os::trash(p) };
        if done.is_err() {
            result = done;
        }
    }
    result
}

/// Links are removed themselves; what they point to stays.
fn remove_for_good(path: &Path) -> io::Result<()> {
    if path.symlink_metadata()?.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// Every name means exactly one file here.
pub fn is_ambiguous(_path: &[u8]) -> bool {
    false
}

// ---- Opening things ----------------------------------------------------------------------------

/// Starts another program. An error that shows up in the first seconds is reported.
pub(super) fn start(command: &mut Command) -> Result<(), String> {
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("No program for it was found.".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.to_string()),
        }
    }
    // Still running: it worked. The thread waits so that no dead process is left behind.
    let _ = std::thread::Builder::new().spawn(move || child.wait());
    Ok(())
}

// ---- Only on Windows ---------------------------------------------------------------------------

pub fn properties(_path: &[u8], _window: isize) {}

pub fn shell_menu(_path: &[u8], _window: isize) -> Result<(), String> {
    Err("Only Windows has this menu.".into())
}

pub fn explorer_menu_installed() -> bool {
    false
}

pub fn set_explorer_menu(_on: bool) -> Result<(), String> {
    Err("Only Windows has this menu.".into())
}

pub fn attach_console() {}
