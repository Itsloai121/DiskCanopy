//! macOS: volumes, the Trash and opening files.
use std::path::PathBuf;
use std::process::Command;

use objc2_foundation::{NSFileManager, NSString, NSURL};
use rustix::fs::{AtFlags, CWD, Stat, statat};

use super::Volume;
use super::unix::{home, io_path, path_bytes, start};
use crate::core::protect::Protected;

pub const FILE_MANAGER: &str = "Finder";

pub fn config_dir() -> Option<PathBuf> {
    Some(home()?.join("Library/Application Support"))
}

// ---- Volumes -----------------------------------------------------------------------------------

fn mounts() -> Vec<libc::statfs> {
    // SAFETY: the first call only counts. The second gets the real size of the list in bytes, and
    // the list is cut to the number of filled entries.
    unsafe {
        let count = libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT).max(0) as usize + 8;
        let mut list: Vec<libc::statfs> = vec![std::mem::zeroed(); count];
        let bytes = (count * size_of::<libc::statfs>()) as libc::c_int;
        let filled = libc::getfsstat(list.as_mut_ptr(), bytes, libc::MNT_NOWAIT).max(0) as usize;
        list.truncate(filled);
        list
    }
}

fn text(field: &[libc::c_char]) -> Vec<u8> {
    field.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect()
}

fn describe(m: &libc::statfs) -> Volume {
    let root = text(&m.f_mntonname);
    let label = match root.as_slice() {
        b"/" => system_name().unwrap_or_else(|| "Macintosh HD".into()),
        p => String::from_utf8_lossy(p.rsplit(|c| *c == b'/').next().unwrap_or_default()).into_owned(),
    };
    let unit = u64::from(m.f_bsize);
    Volume {
        label,
        file_system: String::from_utf8_lossy(&text(&m.f_fstypename)).to_uppercase(),
        total: m.f_blocks * unit,
        free: m.f_bfree * unit,
        remote: m.f_flags & libc::MNT_LOCAL as u32 == 0,
        root,
    }
}

/// The start-up disk appears in /Volumes as a link to `/`.
fn system_name() -> Option<String> {
    let all = std::fs::read_dir("/Volumes").ok()?.flatten();
    let is_system = |e: &std::fs::DirEntry| std::fs::read_link(e.path()).is_ok_and(|to| to.as_os_str() == "/");
    all.into_iter().find(is_system).map(|e| e.file_name().to_string_lossy().into_owned())
}

pub fn volume_of(path: &[u8]) -> Volume {
    rustix::fs::statfs(path).map(|m| describe(&m)).unwrap_or_default()
}

pub fn volumes() -> Vec<Volume> {
    let shown = |v: &Volume| v.total > 0 && (v.root == b"/" || v.root.starts_with(b"/Volumes/"));
    mounts().iter().filter(|m| m.f_flags & libc::MNT_DONTBROWSE as u32 == 0).map(describe).filter(shown).collect()
}

fn device(path: &[u8]) -> Option<u64> {
    Some(statat(CWD, path, AtFlags::empty()).ok()?.st_dev as u64)
}

/// Where another drive begins.
pub struct Borders {
    inside: Vec<u64>,
    whole_mac: bool,
}

impl Borders {
    pub fn new(root: &[u8]) -> Self {
        let whole_mac = root == b"/";
        // macOS keeps the user's files on a second volume that looks like a part of the first.
        let data = if whole_mac { device(b"/System/Volumes/Data") } else { None };
        Borders { inside: device(root).into_iter().chain(data).collect(), whole_mac }
    }

    pub fn crossed(&self, folder: &[u8], name: &[u8], device: u64) -> bool {
        // The same files are already counted in /Users, /Applications and so on.
        let twice = self.whole_mac && folder == b"/System/Volumes" && name == b"Data";
        twice || !self.inside.contains(&device)
    }
}

/// Every Mac since 2006 that can run this system starts from flash memory.
pub fn is_rotational(_: &[u8]) -> bool {
    false
}

/// In iCloud, with only its name kept here.
pub fn is_online_only(s: &Stat) -> bool {
    const SF_DATALESS: u32 = 0x4000_0000;
    s.st_flags & SF_DATALESS != 0
}

pub fn lower_priority() {
    // SAFETY: only changes how much computing time this thread gets.
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0) };
}

// ---- Deleting ----------------------------------------------------------------------------------

/// Folders the system or the account cannot live without, and every place where a drive begins.
pub fn protected() -> Protected {
    let list = |all: &[&str]| all.iter().map(|p| p.as_bytes().to_vec()).collect::<Vec<_>>();
    let mut folders = list(&["/", "/Applications", "/Users", "/Users/Shared", "/Volumes", "/opt", "/opt/homebrew", "/tmp"]);
    folders.extend(mounts().iter().map(|m| text(&m.f_mntonname)));
    if let Some(home) = home() {
        let inside = [
            "",
            "Desktop",
            "Documents",
            ".ssh",
            "Library",
            "Library/Application Support",
            "Library/Containers",
            "Library/Keychains",
            "Library/Mobile Documents",
            "Library/Preferences",
        ];
        for place in [home.clone(), home.canonicalize().unwrap_or(home)] {
            folders.extend(inside.iter().map(|f| path_bytes(place.join(f).as_os_str())));
        }
    }
    Protected {
        folders,
        // Includes /System/Volumes/Data, a second name for everything on the disk.
        whole: list(&["/Library", "/System", "/bin", "/cores", "/dev", "/etc", "/private", "/sbin", "/usr", "/var"]),
        except: list(&["/usr/local", "/private/tmp", "/private/var/tmp", "/private/var/folders", "/var/tmp", "/var/folders"]),
        sep: b'/',
    }
}

pub fn trash(path: &[u8]) -> Result<(), String> {
    let path = std::str::from_utf8(path).map_err(|_| "Its name cannot be handed to the Trash.")?;
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
    })
}

// ---- Opening things ----------------------------------------------------------------------------

/// Opens a file or folder with the program that belongs to it. Paths start with `/`, so none of
/// them can be mistaken for an option.
pub fn open(path: &[u8]) -> Result<(), String> {
    start(Command::new("/usr/bin/open").arg(io_path(path)))
}

pub fn reveal(path: &[u8]) -> Result<(), String> {
    start(Command::new("/usr/bin/open").arg("-R").arg(io_path(path)))
}

pub fn open_terminal(path: &[u8]) -> Result<(), String> {
    start(Command::new("/usr/bin/open").args(["-a", "Terminal"]).arg(io_path(path)))
}
