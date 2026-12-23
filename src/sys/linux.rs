//! Linux: mounted drives, the trash of the desktop standard, and opening files.
use std::collections::{HashMap, HashSet};
use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fs::{CWD, RenameFlags, Stat, renameat_with, statvfs};
use rustix::io::Errno;

use super::unix::{home, io_path, path_bytes, start};
use super::{Volume, join};
use crate::core::protect::Protected;

pub const FILE_MANAGER: &str = "the file manager";

pub fn config_dir() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", ".config")
}

/// A folder from the desktop standard, which programs may move with a variable.
fn xdg(variable: &str, usual: &str) -> Option<PathBuf> {
    let set = std::env::var_os(variable).map(PathBuf::from).filter(|p| p.is_absolute());
    set.or_else(|| Some(home()?.join(usual)))
}

// ---- Mounted drives ----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct Mount {
    device: String,
    point: Vec<u8>,
    kind: String,
    source: Vec<u8>,
}

fn mounts() -> Vec<Mount> {
    parse_mounts(&std::fs::read("/proc/self/mountinfo").unwrap_or_default())
}

/// `36 35 98:0 / /mnt/data rw,noatime master:1 - ext4 /dev/sda1 rw`
fn parse_mounts(text: &[u8]) -> Vec<Mount> {
    let line = |line: &[u8]| {
        let fields: Vec<&[u8]> = line.split(|c| *c == b' ').collect();
        let dash = fields.iter().position(|f| *f == b"-")?;
        let word = |i: usize| fields.get(i).map(|f| String::from_utf8_lossy(f).into_owned());
        Some(Mount { device: word(2)?, point: unescape(fields.get(4)?), kind: word(dash + 1)?, source: unescape(fields.get(dash + 2)?) })
    };
    text.split(|c| *c == b'\n').filter_map(line).collect()
}

/// Spaces and the like are written as `\040`.
fn unescape(field: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((c, after)) = rest.split_first() {
        let code = after.get(..3).filter(|d| *c == b'\\' && d.iter().all(|d| (b'0'..=b'7').contains(d)));
        if let Some(d) = code {
            out.push(d.iter().fold(0u32, |n, d| n * 8 + u32::from(d - b'0')) as u8);
            rest = &after[3..];
        } else {
            out.push(*c);
            rest = after;
        }
    }
    out
}

/// What of `path` lies below `dir`, or None.
fn below<'a>(path: &'a [u8], dir: &[u8]) -> Option<&'a [u8]> {
    let dir = dir.strip_suffix(b"/").unwrap_or(dir);
    path.strip_prefix(dir)?.strip_prefix(b"/").filter(|r| !r.is_empty())
}

/// The mount that `path` lies in. Later mounts cover earlier ones.
fn mount_of<'a>(mounts: &'a [Mount], path: &[u8]) -> Option<&'a Mount> {
    let holds = |m: &&Mount| m.point == path || below(path, &m.point).is_some();
    mounts.iter().filter(holds).max_by_key(|m| m.point.len())
}

/// Folders where another drive begins. A scan stops there, like on Windows.
pub struct Borders(HashMap<Vec<u8>, HashSet<Vec<u8>>>);

impl Borders {
    pub fn new(root: &[u8]) -> Self {
        Borders(Self::find(&mounts(), root, &real(root)))
    }

    /// `real` is `root` without links, which is how the system lists its drives.
    fn find(mounts: &[Mount], root: &[u8], real: &[u8]) -> HashMap<Vec<u8>, HashSet<Vec<u8>>> {
        let own = mount_of(mounts, real);
        let mut out: HashMap<Vec<u8>, HashSet<Vec<u8>>> = HashMap::new();
        for m in mounts {
            // The parts of one btrfs drive are shown as one.
            let same = m.kind == "btrfs" && own.is_some_and(|o| o.kind == m.kind && o.source == m.source);
            let Some(rest) = below(&m.point, real).filter(|_| !same) else { continue };
            let cut = rest.iter().rposition(|c| *c == b'/');
            let folder = cut.map_or(root.to_vec(), |c| join(root, &rest[..c]));
            out.entry(folder).or_default().insert(rest[cut.map_or(0, |c| c + 1)..].to_vec());
        }
        out
    }

    pub fn crossed(&self, folder: &[u8], name: &[u8], _device: u64) -> bool {
        self.0.get(folder).is_some_and(|names| names.contains(name))
    }
}

fn real(path: &[u8]) -> Vec<u8> {
    std::fs::canonicalize(io_path(path)).map_or_else(|_| path.to_vec(), |p| path_bytes(p.as_os_str()))
}

const DISKS: &[&str] = &[
    "apfs", "bcachefs", "btrfs", "exfat", "ext2", "ext3", "ext4", "f2fs", "fuseblk", "hfsplus", "iso9660", "jfs", "ntfs", "ntfs3",
    "reiserfs", "udf", "vfat", "xfs", "zfs",
];
const REMOTE: &[&str] = &["9p", "afs", "ceph", "cifs", "fuse.rclone", "fuse.sshfs", "nfs", "nfs4", "smb3"];

fn describe(m: &Mount) -> Volume {
    let label = match m.point.as_slice() {
        b"/" => "System".into(),
        p => String::from_utf8_lossy(p.rsplit(|c| *c == b'/').next().unwrap_or_default()).into_owned(),
    };
    let (total, free) = statvfs(m.point.as_slice()).map_or((0, 0), |s| (s.f_blocks * s.f_frsize, s.f_bfree * s.f_frsize));
    Volume { root: m.point.clone(), label, file_system: m.kind.clone(), total, free, remote: REMOTE.contains(&m.kind.as_str()) }
}

pub fn volume_of(path: &[u8]) -> Volume {
    mount_of(&mounts(), &real(path)).map(describe).unwrap_or_default()
}

pub fn volumes() -> Vec<Volume> {
    worth_showing(mounts()).iter().map(describe).filter(|v| v.total > 0).collect()
}

/// The drives a person would name: no start-up partitions, no packed programs, nothing twice.
fn worth_showing(mut mounts: Vec<Mount>) -> Vec<Mount> {
    const HIDDEN: &[&[u8]] = &[b"/boot", b"/efi", b"/nix", b"/run/host", b"/snap", b"/var", b"/etc", b"/usr"];
    let real = |m: &Mount| DISKS.contains(&m.kind.as_str()) || REMOTE.contains(&m.kind.as_str());
    let hidden = |m: &Mount| HIDDEN.iter().any(|h| m.point == *h || below(&m.point, h).is_some());
    mounts.retain(|m| m.point == b"/" || real(m) && !hidden(m));
    mounts.sort_by(|a, b| (a.point.len(), &a.point).cmp(&(b.point.len(), &b.point)));
    let mut seen = HashSet::new();
    mounts.retain(|m| seen.insert(if m.kind == "btrfs" { m.source.clone() } else { m.device.clone().into_bytes() }));
    mounts
}

/// Whether the disk has moving parts.
pub fn is_rotational(path: &[u8]) -> bool {
    let Some(device) = mount_of(&mounts(), &real(path)).map(|m| m.device.clone()) else { return false };
    // A partition has no such file itself; its disk is one folder up.
    ["queue/rotational", "../queue/rotational"]
        .iter()
        .find_map(|f| std::fs::read(format!("/sys/dev/block/{device}/{f}")).ok())
        .is_some_and(|t| t.starts_with(b"1"))
}

pub fn is_online_only(_: &Stat) -> bool {
    false
}

pub fn lower_priority() {
    // SAFETY: only changes how much computing time this thread gets; 0 means this thread.
    unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, 10) };
}

// ---- Deleting ----------------------------------------------------------------------------------

/// Folders the system or the account cannot live without, and every place where a drive begins.
pub fn protected() -> Protected {
    let list = |all: &[&str]| all.iter().map(|p| p.as_bytes().to_vec()).collect::<Vec<_>>();
    let mut folders = list(&["/", "/home", "/media", "/mnt", "/nix", "/opt", "/root", "/snap", "/srv", "/tmp"]);
    folders.extend(mounts().into_iter().map(|m| m.point));
    if let Some(home) = home() {
        let inside = ["", "Desktop", "Documents", ".config", ".local", ".local/share", ".ssh", ".gnupg"];
        for place in [home.clone(), home.canonicalize().unwrap_or(home)] {
            folders.extend(inside.iter().map(|f| path_bytes(place.join(f).as_os_str())));
        }
    }
    Protected {
        folders,
        whole: list(&[
            "/bin", "/boot", "/dev", "/efi", "/etc", "/lib", "/lib32", "/lib64", "/libx32", "/proc", "/run", "/sbin", "/sys", "/usr",
            "/var",
        ]),
        except: list(&["/usr/local", "/var/tmp", "/run/media"]),
        sep: b'/',
    }
}

/// Moves something to the trash as described in the freedesktop.org trash specification.
pub fn trash(path: &[u8]) -> Result<(), String> {
    let file = io_path(path);
    let device = file.symlink_metadata().map_err(|e| e.to_string())?.dev();
    let home_trash = xdg("XDG_DATA_HOME", ".local/share").map(|d| d.join("Trash"));
    if let Some(home_trash) = home_trash
        && make_private(&home_trash).is_ok_and(|d| d == device)
    {
        return move_into(&home_trash, &file, path);
    }
    // Another drive has a trash of its own, so nothing has to be copied.
    let none = "This drive has no trash. Use Shift+Del to delete for good.";
    let top = mount_of(&mounts(), &real(file.parent().ok_or(none)?.as_os_str().as_bytes())).ok_or(none)?.point.clone();
    let uid = rustix::process::getuid().as_raw();
    let shared = io_path(&join(&top, b".Trash"));
    // The shared folder must have the bit that keeps people from deleting each other's things.
    let usable = shared.symlink_metadata().is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    let own = io_path(&join(&top, format!(".Trash-{uid}").as_bytes()));
    let places = usable.then(|| shared.join(uid.to_string())).into_iter().chain([own]);
    let place = places.into_iter().find(|p| make_private(p).is_ok_and(|d| d == device)).ok_or(none)?;
    let real_path = super::real_path(path).ok_or("It cannot be found.")?;
    move_into(&place, &file, below(&real_path, &top).ok_or(none)?)
}

/// Makes a folder that only this user can open and gives its device. Refuses folders of others.
fn make_private(dir: &Path) -> io::Result<u64> {
    let mut make = DirBuilder::new();
    make.mode(0o700);
    match make.create(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => make.recursive(true).create(dir)?,
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let m = dir.symlink_metadata()?;
    // The user may have moved the trash in their own home with a link; a stranger's link is a trap.
    let m = if m.is_symlink() && m.uid() == rustix::process::getuid().as_raw() { dir.metadata()? } else { m };
    if m.is_dir() && m.uid() == rustix::process::getuid().as_raw() { Ok(m.dev()) } else { Err(io::ErrorKind::PermissionDenied.into()) }
}

/// `origin` is what the trash remembers as the old place.
fn move_into(trash: &Path, file: &Path, origin: &[u8]) -> Result<(), String> {
    let (files, infos) = (trash.join("files"), trash.join("info"));
    make_private(&files).and(make_private(&infos)).map_err(|e| e.to_string())?;
    let name = file.file_name().ok_or("It has no name.")?.as_bytes();
    let name = &name[..name.len().min(230)]; // leaves room for the number and the ending
    let when = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let text = format!("[Trash Info]\nPath={}\nDeletionDate={when}\n", percent_encode(origin));
    for i in 1..10_000 {
        let mut try_name = name.to_vec();
        if i > 1 {
            try_name.extend(format!(".{i}").bytes());
        }
        let info = infos.join(io_path(&[&try_name[..], b".trashinfo"].concat()));
        // Making the note first reserves the name, also against other programs.
        let mut note = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        let moved = note.write_all(text.as_bytes()).and_then(|()| move_without_replacing(file, &files.join(io_path(&try_name))));
        let Err(e) = moved else { return Ok(()) };
        let _ = std::fs::remove_file(&info);
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e.to_string());
        }
    }
    Err("The trash is full of things with this name.".into())
}

fn move_without_replacing(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Some file systems cannot promise this in one step.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => match to.symlink_metadata() {
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => std::fs::rename(from, to),
        },
        r => Ok(r?),
    }
}

fn percent_encode(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path {
        if c.is_ascii_alphanumeric() || b"/-_.~".contains(c) {
            out.push(char::from(*c));
        } else {
            out += &format!("%{c:02X}");
        }
    }
    out
}

// ---- Opening things ----------------------------------------------------------------------------

/// Opens a file or folder with the program that belongs to it. Paths start with `/`, so none of
/// them can be mistaken for an option.
pub fn open(path: &[u8]) -> Result<(), String> {
    start(Command::new("xdg-open").arg(io_path(path)))
}

pub fn reveal(path: &[u8]) -> Result<(), String> {
    let mut ask = Command::new("dbus-send");
    ask.args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1"]);
    ask.arg("org.freedesktop.FileManager1.ShowItems").arg(format!("array:string:file://{}", percent_encode(path))).arg("string:");
    let parent = path.iter().rposition(|c| *c == b'/').map_or(path, |i| &path[..i.max(1)]);
    start(&mut ask).or_else(|_| open(parent))
}

pub fn open_terminal(path: &[u8]) -> Result<(), String> {
    const TERMINALS: &[&str] = &[
        "xdg-terminal-exec",
        "x-terminal-emulator",
        "gnome-terminal",
        "ptyxis",
        "kgx",
        "konsole",
        "xfce4-terminal",
        "kitty",
        "alacritty",
        "foot",
        "xterm",
    ];
    // The path is only used as the starting folder: a folder name must never become a command.
    let found = TERMINALS.iter().any(|t| start(Command::new(t).current_dir(io_path(path))).is_ok());
    if found { Ok(()) } else { Err("No terminal program was found.".into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &[u8] = br"22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:21 / /proc rw,nosuid - proc proc rw
24 22 8:1 / /boot/efi rw - vfat /dev/sda1 rw
25 22 8:3 / /home rw - btrfs /dev/sda3 rw,subvol=/home
26 25 8:3 / /home/me/snapshots rw - btrfs /dev/sda3 rw,subvol=/snaps
27 22 8:17 / /media/me/My\040Disk rw - fuseblk /dev/sdb1 rw
28 22 7:1 / /snap/core/1 ro - squashfs /dev/loop1 ro
29 22 8:17 / /mnt/again rw - fuseblk /dev/sdb1 rw
broken line
";

    #[test]
    fn mounts_are_understood() {
        let m = parse_mounts(EXAMPLE);
        assert_eq!(m.len(), 8);
        assert_eq!(m[5].point, b"/media/me/My Disk");
        assert_eq!(mount_of(&m, b"/home/me/x").unwrap().device, "8:3");
        assert_eq!(mount_of(&m, b"/homes").unwrap().point, b"/");
        let shown: Vec<_> = worth_showing(m).into_iter().map(|m| String::from_utf8(m.point).unwrap()).collect();
        assert_eq!(shown, ["/", "/home", "/mnt/again"]);
    }

    #[test]
    fn a_scan_stops_at_other_drives() {
        let m = parse_mounts(EXAMPLE);
        let b = Borders(Borders::find(&m, b"/", b"/"));
        assert!(b.crossed(b"/", b"proc", 0) && b.crossed(b"/", b"home", 0) && b.crossed(b"/media/me", b"My Disk", 0));
        assert!(!b.crossed(b"/", b"media", 0));
        // Through a link, and inside one btrfs drive.
        let b = Borders(Borders::find(&m, b"/link", b"/home"));
        assert!(!b.crossed(b"/link/me", b"snapshots", 0));
        let b = Borders(Borders::find(&m, b"/link", b"/media"));
        assert!(b.crossed(b"/link/me", b"My Disk", 0));
    }

    #[test]
    fn odd_names_are_encoded() {
        assert_eq!(percent_encode("/a b,%/ملف\n".as_bytes()), "/a%20b%2C%25/%D9%85%D9%84%D9%81%0A");
        assert_eq!(unescape(br"a\040b\134\9"), br"a b\\9");
    }

    #[test]
    fn the_trash_keeps_things_apart_and_remembers_their_place() {
        let t = tempfile::tempdir().unwrap();
        let trash = t.path().join("Trash");
        make_private(&trash).unwrap();
        for text in ["one", "two"] {
            let file = t.path().join("a b.txt");
            std::fs::write(&file, text).unwrap();
            move_into(&trash, &file, b"/old/a b.txt").unwrap();
            assert!(!file.exists());
        }
        assert_eq!(std::fs::read(trash.join("files/a b.txt")).unwrap(), b"one");
        assert_eq!(std::fs::read(trash.join("files/a b.txt.2")).unwrap(), b"two");
        let note = std::fs::read_to_string(trash.join("info/a b.txt.2.trashinfo")).unwrap();
        assert!(note.starts_with("[Trash Info]\nPath=/old/a%20b.txt\nDeletionDate=20"), "{note}");
        // A missing file leaves no note behind.
        assert!(move_into(&trash, &t.path().join("gone"), b"/old/gone").is_err());
        assert!(!trash.join("info/gone.trashinfo").exists());
    }
}
