use std::cell::RefCell;
use std::ffi::{OsStr, OsString, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HRESULT, Interface, Owned, PCSTR, PCWSTR, PWSTR, w};

use super::{Entry, ListError, Volume, clamp_time, join, wtf8};
use crate::core::protect::Protected;

pub const SEP: u8 = b'\\';
pub const TRASH: &str = "Recycle Bin";
pub const FILE_MANAGER: &str = "Explorer";

// ---- Text and paths ----------------------------------------------------------------------------

/// Ends with a zero, as Windows wants it.
fn wide(bytes: &[u8]) -> Vec<u16> {
    let mut w = wtf8::decode(bytes);
    w.push(0);
    w
}

fn bytes(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    encode_until_zero(units, &mut out);
    out
}

fn encode_until_zero(units: &[u16], out: &mut Vec<u8>) {
    wtf8::encode(units.iter().copied().take_while(|u| *u != 0), out);
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// With the prefix that lifts the 260 character limit and switches off all rewriting of names.
fn verbatim(path: &[u8]) -> Vec<u8> {
    if path.starts_with(br"\\?\") {
        path.to_vec()
    } else if let Some(share) = path.strip_prefix(br"\\") {
        [br"\\?\UNC\", share].concat()
    } else {
        [br"\\?\", path].concat()
    }
}

/// For opening files.
pub fn io_path(path: &[u8]) -> PathBuf {
    OsString::from_wide(&wtf8::decode(&verbatim(path))).into()
}

pub fn path_bytes(path: &OsStr) -> Vec<u8> {
    let mut out = Vec::new();
    wtf8::encode(path.encode_wide(), &mut out);
    out
}

/// Turns what a user typed into a full path. None for an empty text.
pub fn full_path(path: &OsStr) -> Option<Vec<u8>> {
    let given = path_bytes(path);
    let trimmed = given.trim_ascii().trim_ascii_start();
    let mut p: Vec<u8> = trimmed.iter().map(|c| if *c == b'/' { b'\\' } else { *c }).collect();
    let is_quote = |c: &u8| matches!(c, b'"' | b' ' | b'\t');
    p.drain(..p.iter().position(|c| !is_quote(c))?);
    p.truncate(p.iter().rposition(|c| !is_quote(c))? + 1);
    if let Some(share) = p.strip_prefix(br"\\?\UNC\") {
        p = [br"\\", share].concat();
    } else if let Some(rest) = p.strip_prefix(br"\\?\") {
        p = rest.to_vec();
    }
    if p.len() == 2 && p[1] == b':' {
        p.push(b'\\');
    }
    let given = wide(&p);
    let mut full = vec![0u16; 32768];
    // SAFETY: `given` ends with a zero and the buffer's length is passed with it.
    let n = unsafe { GetFullPathNameW(PCWSTR(given.as_ptr()), Some(&mut full), None) } as usize;
    if n > 0 && n < full.len() {
        p = bytes(&full[..n]);
    }
    while p.len() > 3 && p.last() == Some(&b'\\') {
        p.pop();
    }
    if p.get(1) == Some(&b':') {
        p[0].make_ascii_uppercase();
    }
    Some(p)
}

fn known_folder(id: &GUID) -> Option<Vec<u8>> {
    // SAFETY: Windows returns a zero-terminated text that has to be freed, also after an error.
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = bytes(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        Some(path)
    }
}

pub(super) fn config_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_RoamingAppData).map(|p| OsString::from_wide(&wtf8::decode(&p)).into())
}

// ---- Volumes -----------------------------------------------------------------------------------

fn no_disk_prompts() {
    // Empty card readers must not raise a "please insert a disk" box.
    // SAFETY: only changes how this thread reports errors.
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
}

pub fn volume_of(path: &[u8]) -> Volume {
    let given = wide(path);
    let mut v = Volume::default();
    let mut root = [0u16; 261];
    // SAFETY: the texts end with a zero and every buffer is passed with its length.
    unsafe {
        if GetVolumePathNameW(PCWSTR(given.as_ptr()), &mut root).is_err() {
            return v;
        }
        v.root = bytes(&root);
        let root = PCWSTR(root.as_ptr());
        v.remote = GetDriveTypeW(root) == DRIVE_REMOTE;
        let _ = GetDiskFreeSpaceExW(root, None, Some(&mut v.total), Some(&mut v.free));
        let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
        if GetVolumeInformationW(root, Some(&mut label), None, None, None, Some(&mut fs)).is_ok() {
            v.label = text(&label);
            v.file_system = text(&fs);
        }
    }
    v
}

const DRIVE_REMOTE: u32 = 4;

/// Drives that can be scanned.
pub fn volumes() -> Vec<Volume> {
    no_disk_prompts();
    // SAFETY: takes nothing and returns a number.
    let mask = unsafe { GetLogicalDrives() };
    let letters = (0..26u8).filter(|i| mask >> i & 1 != 0);
    letters.map(|i| volume_of(&[b'A' + i, b':', b'\\'])).filter(|v| v.total > 0).collect()
}

fn cluster_size(root: &[u8]) -> u64 {
    let root = wide(root);
    let (mut sectors, mut bytes) = (0, 0);
    // SAFETY: the text ends with a zero; the numbers live until the call returns.
    let ok = unsafe { GetDiskFreeSpaceW(PCWSTR(root.as_ptr()), Some(&mut sectors), Some(&mut bytes), None, None) };
    if ok.is_ok() { (u64::from(sectors) * u64::from(bytes)).max(1) } else { 4096 }
}

/// A disk with moving parts. False when unknown.
pub fn is_rotational(path: &[u8]) -> bool {
    if path.get(1) != Some(&b':') {
        return false;
    }
    let device = wide(&[br"\\.\", &path[..2]].concat());
    let ask =
        STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, ..Default::default() };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    // SAFETY: both structs are passed with their real sizes and outlive the call.
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let Ok(h) = CreateFileW(PCWSTR(device.as_ptr()), 0, share, None, OPEN_EXISTING, Default::default(), None) else {
            return false;
        };
        let h = Owned::new(h);
        DeviceIoControl(
            *h,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const ask).cast()),
            size_of_val(&ask) as u32,
            Some((&raw mut answer).cast()),
            size_of_val(&answer) as u32,
            None,
            None,
        )
        .is_ok()
            && answer.IncursSeekPenalty
    }
}

// ---- Listing folders ---------------------------------------------------------------------------

/// Lets an administrator's scan look into every folder. Does nothing for other accounts.
pub fn prepare_scan() {
    // SAFETY: the token is closed by its owner and the struct lives until the call returns.
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_err() {
            return;
        }
        let token = Owned::new(token);
        let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        if LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut p.Privileges[0].Luid).is_ok() {
            let _ = AdjustTokenPrivileges(*token, false, Some(&p), 0, None, None);
        }
    }
}

const BUFFER: usize = 64 * 1024;

/// Where to find what in one record. Neither kind asks for the short 8.3 name, which would make
/// NTFS look up every file a second time.
struct Layout {
    first: FILE_INFO_BY_HANDLE_CLASS,
    next: FILE_INFO_BY_HANDLE_CLASS,
    tag: usize,
    id: Option<usize>,
    name: usize,
}

const WITH_ID: Layout = Layout {
    first: FileIdExtdDirectoryRestartInfo,
    next: FileIdExtdDirectoryInfo,
    tag: offset_of!(FILE_ID_EXTD_DIR_INFO, ReparsePointTag),
    id: Some(offset_of!(FILE_ID_EXTD_DIR_INFO, FileId)),
    name: offset_of!(FILE_ID_EXTD_DIR_INFO, FileName),
};
const WITHOUT_ID: Layout = Layout {
    first: FileFullDirectoryRestartInfo,
    next: FileFullDirectoryInfo,
    tag: offset_of!(FILE_FULL_DIR_INFO, EaSize), // for links this field holds their kind
    id: None,
    name: offset_of!(FILE_FULL_DIR_INFO, FileName),
};

#[repr(C, align(8))]
struct Buffer([u8; BUFFER]);

pub struct Lister {
    buffer: Box<Buffer>,
    name: Vec<u8>,
    ntfs: bool,
    cluster: u64,
}

impl Lister {
    pub fn new(root: &[u8]) -> Self {
        no_disk_prompts();
        let v = volume_of(root);
        Lister {
            buffer: Box::new(Buffer([0; BUFFER])),
            name: Vec::with_capacity(512),
            ntfs: v.file_system.eq_ignore_ascii_case("NTFS"),
            cluster: cluster_size(&v.root),
        }
    }

    /// Calls `add` for everything in the folder until it returns false.
    pub fn list(&mut self, path: &[u8], root: bool, add: &mut dyn FnMut(&Entry) -> bool) -> Result<(), ListError> {
        let path = verbatim(path);
        let name = wide(&path);
        // The scan root may itself be a link the user picked on purpose, so only that one is followed.
        let link = if root { FILE_FLAGS_AND_ATTRIBUTES(0) } else { FILE_FLAG_OPEN_REPARSE_POINT };
        // SAFETY: the name ends with a zero; the handle is closed by its owner.
        let folder = unsafe {
            Owned::new(
                CreateFileW(
                    PCWSTR(name.as_ptr()),
                    (FILE_LIST_DIRECTORY | SYNCHRONIZE).0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_BACKUP_SEMANTICS | link,
                    None,
                )
                .map_err(list_error)?,
            )
        };
        let layout = if self.ntfs { &WITH_ID } else { &WITHOUT_ID };
        let mut first = true;
        loop {
            let class = if first { layout.first } else { layout.next };
            let to = (&raw mut self.buffer.0).cast();
            // SAFETY: Windows writes at most BUFFER bytes into a buffer of that size, aligned to 8.
            if let Err(e) = unsafe { GetFileInformationByHandleEx(*folder, class, to, BUFFER as u32) } {
                if e.code() == HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                    return Ok(());
                }
                // Some network and virtual file systems only support the classic call.
                return if first { self.list_classic(&path, add) } else { Err(list_error(e)) };
            }
            first = false;
            if !self.read_buffer(layout, add) {
                return Ok(());
            }
        }
    }

    /// Goes through the records that Windows wrote. Reads bytes only, so a broken file system
    /// driver can cause wrong numbers at most. False to stop.
    fn read_buffer(&mut self, layout: &Layout, add: &mut dyn FnMut(&Entry) -> bool) -> bool {
        type Info = FILE_FULL_DIR_INFO; // both kinds start with the same fields
        let mut at = 0;
        loop {
            let rec = &self.buffer.0[at..];
            let Some(head) = rec.get(..layout.name) else { return true };
            let u32_at = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().expect("4 bytes"));
            let u64_at = |o: usize| u64::from_le_bytes(head[o..o + 8].try_into().expect("8 bytes"));
            let len = u32_at(offset_of!(Info, FileNameLength)) as usize;
            let Some(raw) = rec[head.len()..].get(..len) else { return true };
            self.name.clear();
            wtf8::encode(raw.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)), &mut self.name);
            let info = Found {
                attributes: u32_at(offset_of!(Info, FileAttributes)),
                tag: u32_at(layout.tag),
                size: u64_at(offset_of!(Info, EndOfFile)),
                alloc: u64_at(offset_of!(Info, AllocationSize)),
                changed: u64_at(offset_of!(Info, LastWriteTime)),
                id: layout.id.map_or(0, u64_at),
            };
            let next = u32_at(offset_of!(Info, NextEntryOffset)) as usize;
            if !info.report(&self.name, add) {
                return false;
            }
            if next == 0 || at + next >= BUFFER {
                return true;
            }
            at += next;
        }
    }

    fn list_classic(&mut self, path: &[u8], add: &mut dyn FnMut(&Entry) -> bool) -> Result<(), ListError> {
        let pattern = wide(&join(path, b"*"));
        let mut d = WIN32_FIND_DATAW::default();
        // SAFETY: the pattern ends with a zero, `d` is the struct this level asks for, and the search
        // handle is closed on every way out of the loop.
        unsafe {
            let search = FindFirstFileExW(
                PCWSTR(pattern.as_ptr()),
                FindExInfoBasic,
                (&raw mut d).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            );
            let search = match search {
                Ok(h) => h,
                Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => return Ok(()),
                Err(e) => return Err(list_error(e)),
            };
            loop {
                self.name.clear();
                encode_until_zero(&d.cFileName, &mut self.name);
                let size = u64::from(d.nFileSizeHigh) << 32 | u64::from(d.nFileSizeLow);
                let online = d.dwFileAttributes & FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 != 0;
                let info = Found {
                    attributes: d.dwFileAttributes,
                    tag: d.dwReserved0,
                    size,
                    alloc: if online { 0 } else { size.div_ceil(self.cluster).saturating_mul(self.cluster) },
                    changed: u64::from(d.ftLastWriteTime.dwHighDateTime) << 32 | u64::from(d.ftLastWriteTime.dwLowDateTime),
                    id: 0,
                };
                if !info.report(&self.name, add) || FindNextFileW(search, &mut d).is_err() {
                    break;
                }
            }
            let _ = FindClose(search);
        }
        Ok(())
    }
}

struct Found {
    attributes: u32,
    tag: u32,
    size: u64,
    alloc: u64,
    changed: u64,
    id: u64,
}

impl Found {
    fn report(self, name: &[u8], add: &mut dyn FnMut(&Entry) -> bool) -> bool {
        if matches!(name, b"" | b"." | b"..") {
            return true;
        }
        const NAME_SURROGATE: u32 = 0x2000_0000; // set for every kind of link that points elsewhere
        let has = |a: FILE_FLAGS_AND_ATTRIBUTES| self.attributes & a.0 != 0;
        let dir = has(FILE_ATTRIBUTE_DIRECTORY);
        add(&Entry {
            name,
            dir,
            link: has(FILE_ATTRIBUTE_REPARSE_POINT) && self.tag & NAME_SURROGATE != 0,
            cloud: !dir && has(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN),
            size: self.size,
            alloc: self.alloc,
            mtime: clamp_time((self.changed / 10_000_000) as i64 - 11_644_473_600),
            id: self.id,
        })
    }
}

fn list_error(e: windows::core::Error) -> ListError {
    match WIN32_ERROR::from_error(&e) {
        Some(ERROR_ACCESS_DENIED) => ListError::Denied,
        Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => ListError::Gone,
        _ => ListError::Other(e.message()),
    }
}

// ---- Reading files and owners ------------------------------------------------------------------

/// Never downloads online-only files and never blocks other programs.
pub fn open_to_compare(path: &[u8]) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
        .custom_flags((FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL).0)
        .open(io_path(path))
}

pub fn lower_priority() {
    // SAFETY: the pseudo handle always means this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// The owner's security identifier.
pub fn owner_id(path: &[u8]) -> Option<Vec<u8>> {
    let path = wide(&verbatim(path));
    let mut buf = [0u64; 64]; // aligned; far larger than an owner alone needs
    let sd = PSECURITY_DESCRIPTOR(buf.as_mut_ptr().cast());
    let (mut need, mut sid, mut defaulted) = (0, PSID::default(), Default::default());
    // SAFETY: Windows gets the real buffer size. The identifier it returns points into that buffer
    // and is checked before its length is used to copy it.
    unsafe {
        let ok = GetFileSecurityW(PCWSTR(path.as_ptr()), OWNER_SECURITY_INFORMATION.0, Some(sd), size_of_val(&buf) as u32, &mut need);
        if !ok.as_bool() || GetSecurityDescriptorOwner(sd, &mut sid, &mut defaulted).is_err() || !IsValidSid(sid).as_bool() {
            return None;
        }
        Some(std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize).to_vec())
    }
}

pub fn owner_name(id: &[u8]) -> String {
    // A copy with the alignment that Windows expects.
    let mut copy = vec![0u32; id.len().div_ceil(4)];
    for (to, from) in copy.iter_mut().zip(id.chunks(4)) {
        let mut b = [0; 4];
        b[..from.len()].copy_from_slice(from);
        *to = u32::from_ne_bytes(b);
    }
    let sid = PSID(copy.as_mut_ptr().cast());
    let (mut name, mut domain) = ([0u16; 257], [0u16; 257]);
    let (mut n, mut d, mut kind) = (257, 257, SID_NAME_USE::default());
    // SAFETY: the copy came from `owner_id` and is as long as the identifier says; buffers are passed
    // with their sizes; the text from Windows is freed after it was copied.
    unsafe {
        let (to_name, to_domain) = (PWSTR(name.as_mut_ptr()), PWSTR(domain.as_mut_ptr()));
        if LookupAccountSidW(None, sid, Some(to_name), &mut n, Some(to_domain), &mut d, &mut kind).is_ok() {
            let (name, domain) = (text(&name), text(&domain));
            return if domain.is_empty() { name } else { format!("{domain}\\{name}") };
        }
        let mut p = PWSTR::null();
        if ConvertSidToStringSidW(sid, &mut p).is_err() {
            return "(unknown)".into();
        }
        let s = String::from_utf16_lossy(p.as_wide());
        LocalFree(Some(HLOCAL(p.0.cast())));
        s
    }
}

// ---- Deleting ----------------------------------------------------------------------------------

/// Folders Windows or the account cannot live without.
pub fn protected() -> Protected {
    let folder = |id: &GUID| known_folder(id).unwrap_or_default();
    let ids = [
        FOLDERID_ProgramFiles,
        FOLDERID_ProgramFilesX86,
        FOLDERID_ProgramData,
        FOLDERID_UserProfiles,
        FOLDERID_Profile,
        FOLDERID_RoamingAppData,
        FOLDERID_LocalAppData,
        FOLDERID_Desktop,
        FOLDERID_Documents,
    ];
    let windows = known_folder(&FOLDERID_Windows).unwrap_or_else(|| br"C:\Windows".to_vec());
    Protected { folders: ids.iter().map(folder).collect(), except: vec![join(&windows, b"Temp")], whole: vec![windows], sep: SEP }
}

/// Runs `work` where Windows' own dialogs and shell objects are allowed.
fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: every successful start is matched by one end on the same thread.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
        let out = work();
        if started {
            CoUninitialize();
        }
        out
    }
}

/// Moves to the Recycle Bin, or deletes for good. Windows still warns by itself when something is
/// too big for the Recycle Bin. `window` owns those dialogs. Callers check what is really gone.
pub fn remove(paths: &[Vec<u8>], permanent: bool, window: isize) -> Result<(), String> {
    let work = || {
        // SAFETY: plain calls on an object that lives until the end of the block; texts end with zero.
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let undo = if permanent { FILEOPERATION_FLAGS(0) } else { FOF_ALLOWUNDO | FOF_WANTNUKEWARNING };
            op.SetOperationFlags(FOF_NOCONFIRMATION | undo)?;
            if window != 0 {
                op.SetOwnerWindow(HWND(window as *mut c_void))?;
            }
            for p in paths {
                let p = wide(p);
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(p.as_ptr()), None) {
                    op.DeleteItem(&item, None)?;
                }
            }
            op.PerformOperations()
        }
    };
    with_com(work).map_err(|e| e.message())
}

/// Windows quietly changes names that end in a dot or space, so such a path could hit another file.
pub fn is_ambiguous(path: &[u8]) -> bool {
    path.split(|c| *c == SEP).any(|part| part.ends_with(b".") || part.ends_with(b" "))
        || path.iter().skip(2).any(|c| matches!(c, b':' | b'/' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|') || *c < 32)
}

// ---- Opening things ----------------------------------------------------------------------------

fn run(file: &[u8], arguments: PCWSTR, folder: Option<&[u8]>) -> Result<(), String> {
    let file = wide(file);
    let folder = folder.map(wide);
    let dir = folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
    // SAFETY: all texts end with a zero or are null.
    let r = with_com(|| unsafe { ShellExecuteW(None, None, PCWSTR(file.as_ptr()), arguments, dir, SW_SHOWNORMAL) });
    if r.0 as isize > 32 { Ok(()) } else { Err(io::Error::last_os_error().to_string()) }
}

/// Opens a file or folder with the program that belongs to it.
pub fn open(path: &[u8]) -> Result<(), String> {
    run(path, PCWSTR::null(), None)
}

/// The path is only used as the starting folder: a folder name must never become a command.
pub fn open_terminal(path: &[u8]) -> Result<(), String> {
    run(b"wt.exe", w!("-d ."), Some(path)).or_else(|_| run(b"powershell.exe", PCWSTR::null(), Some(path)))
}

/// An item id that frees itself.
struct ItemId(*mut ITEMIDLIST);

impl ItemId {
    fn new(path: &[u8]) -> Result<Self, String> {
        let path = wide(path);
        let mut id = std::ptr::null_mut();
        // SAFETY: the text ends with a zero; `id` is only used after success.
        unsafe { SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut id, 0, None) }.map_err(|e| e.message())?;
        Ok(ItemId(id))
    }
}

impl Drop for ItemId {
    fn drop(&mut self) {
        // SAFETY: Windows allocated it and nobody else frees it.
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}

/// Shows the item in Explorer.
pub fn reveal(path: &[u8]) -> Result<(), String> {
    with_com(|| {
        let id = ItemId::new(path)?;
        // SAFETY: `id` lives until the call returns.
        unsafe { SHOpenFolderAndSelectItems(id.0, None, 0) }.map_err(|e| e.message())
    })
}

/// Must be called on the window's thread.
pub fn properties(path: &[u8], window: isize) {
    let path = wide(path);
    // SAFETY: the text ends with a zero.
    let _ = unsafe { SHObjectProperties(Some(HWND(window as *mut c_void)), SHOP_FILEPATH, PCWSTR(path.as_ptr()), None) };
}

thread_local! {
    /// The Explorer menu that is open now; it draws some of its parts itself.
    static OPEN_MENU: RefCell<Option<IContextMenu2>> = const { RefCell::new(None) };
}

unsafe extern "system" fn menu_messages(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM) {
        let menu = OPEN_MENU.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
        // SAFETY: passes on exactly what Windows sent.
        if menu.is_some_and(|menu| unsafe { menu.HandleMenuMsg(m, w, l) }.is_ok()) {
            return LRESULT(0);
        }
    }
    // SAFETY: the normal way on for every other message.
    unsafe { DefSubclassProc(hwnd, m, w, l) }
}

/// Explorer's own right-click menu at the mouse position. Must be called on the window's thread.
pub fn shell_menu(path: &[u8], window: isize) -> Result<(), String> {
    const FIRST: u32 = 1;
    const SUBCLASS: usize = 1;
    let hwnd = HWND(window as *mut c_void);
    let id = ItemId::new(path)?;
    let show = || {
        // SAFETY: `child` points into `id`, which outlives the block; the menu is destroyed and the
        // message hook removed before returning.
        unsafe {
            let mut child = std::ptr::null_mut();
            let folder: IShellFolder = SHBindToParent(id.0, Some(&mut child))?;
            let items: IContextMenu = folder.GetUIObjectOf(hwnd, &[child.cast_const()], None)?;
            let menu = Owned::new(CreatePopupMenu()?);
            items.QueryContextMenu(*menu, 0, FIRST, 0x7FFF, CMF_NORMAL).ok()?;
            let mut at = POINT::default();
            GetCursorPos(&mut at)?;
            OPEN_MENU.set(items.cast().ok());
            let _ = SetWindowSubclass(hwnd, Some(menu_messages), SUBCLASS, 0);
            let picked = TrackPopupMenuEx(*menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, hwnd, None).0 as u32;
            let _ = RemoveWindowSubclass(hwnd, Some(menu_messages), SUBCLASS);
            OPEN_MENU.set(None);
            if picked >= FIRST {
                let run = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd,
                    lpVerb: PCSTR((picked - FIRST) as usize as *const u8), // a number instead of a name
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                items.InvokeCommand(&run)?;
            }
            Ok::<_, windows::core::Error>(())
        }
    };
    show().map_err(|e| e.message())
}

// ---- "Scan with DiskCanopy" in Explorer --------------------------------------------------------

const MENU_KEYS: [PCWSTR; 2] = [w!(r"Software\Classes\Directory\shell\DiskCanopy"), w!(r"Software\Classes\Drive\shell\DiskCanopy")];

pub fn explorer_menu_installed() -> bool {
    let mut key = HKEY::default();
    // SAFETY: the key is closed right after it was opened.
    unsafe {
        let found = RegOpenKeyExW(HKEY_CURRENT_USER, MENU_KEYS[0], None, KEY_READ, &mut key).is_ok();
        if found {
            let _ = RegCloseKey(key);
        }
        found
    }
}

pub fn set_explorer_menu(on: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = String::from_utf8(path_bytes(exe.as_os_str())).map_err(|e| e.to_string())?;
    // "%1\." also works for drives, where "%1" ends in a backslash that would escape the quote.
    let values = [
        (w!(""), w!(""), "Scan with DiskCanopy".into()),
        (w!(""), w!("Icon"), format!("\"{exe}\",0")),
        (w!("command"), w!(""), format!("\"{exe}\" \"%1\\.\"")),
    ];
    for key in MENU_KEYS {
        // SAFETY: only touches the two keys above, which belong to this app; sizes are in bytes.
        unsafe {
            if !on {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, key);
                continue;
            }
            for (sub, name, value) in &values {
                let mut h = HKEY::default();
                RegCreateKeyW(HKEY_CURRENT_USER, key, &mut h).ok().map_err(|e| e.message())?;
                let data = wide(value.as_bytes());
                let size = size_of_val(&data[..]) as u32;
                let set = RegSetKeyValueW(h, *sub, *name, REG_SZ.0, Some(data.as_ptr().cast()), size);
                let _ = RegCloseKey(h);
                set.ok().map_err(|e| e.message())?;
            }
        }
    }
    Ok(())
}

/// Lets the script commands print into the terminal they were started from.
pub fn attach_console() {
    // SAFETY: takes no pointers; fails harmlessly when there is no terminal.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}
