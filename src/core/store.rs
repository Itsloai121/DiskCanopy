//! The scan result tree.
//!
//! Every file and folder is one small [`Node`] with a fixed number. Nodes live in blocks that are
//! never moved or freed while the tree exists, and every field is atomic. That lets the window read
//! the tree while scan threads are still adding to it, without a single line of unsafe code.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, Ordering::*};

use super::text::same_ignoring_case;

pub const NONE: u32 = u32::MAX;

/// What is special about a node.
pub mod flag {
    pub const DIR: u16 = 1;
    /// Link, junction or another drive mounted here: listed, never followed.
    pub const LINK: u16 = 2;
    /// The folder could not be opened.
    pub const DENIED: u16 = 4;
    /// Another name of a file that is already counted on disk.
    pub const HARD_DUP: u16 = 8;
    /// Deleted through the app.
    pub const REMOVED: u16 = 16;
    /// Online-only: opening it would download it.
    pub const CLOUD: u16 = 32;
}

const BLOCK: usize = 1 << 14;
const MAX_BLOCKS: usize = 1 << 14; // 268 million entries

#[derive(Default)]
struct Node {
    size: AtomicU64,  // folders: total of everything below
    alloc: AtomicU64, // bytes really used on disk
    kids: AtomicU64,  // low half: first child, high half: how many (children are neighbours)
    mtime: AtomicU32, // folders: newest change below
    parent: AtomicU32,
    files: AtomicU32,      // files below (folders only)
    dirs: AtomicU32,       // folders below (folders only)
    name_block: AtomicU32, // which text block, and where in it
    name_start: AtomicU32,
    name_len: AtomicU16,
    flags: AtomicU16,
}

/// Plain values for a node that is about to be added.
#[derive(Clone, Copy, Default, Debug)]
pub struct NewNode {
    pub size: u64,
    pub alloc: u64,
    pub mtime: u32,
    pub files: u32,
    pub dirs: u32,
    pub name_start: u32,
    pub name_len: u16,
    pub flags: u16,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Totals {
    pub size: u64,
    pub alloc: u64,
    pub files: u32,
    pub dirs: u32,
}

/// The tree outgrew the memory or the largest size it can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Full;

/// Blocks that are made when needed and never move, so readers need no lock.
type Blocks<T> = Vec<OnceLock<Box<[T]>>>;

pub struct Store {
    nodes: Blocks<Node>,
    names: Blocks<OnceLock<Box<[u8]>>>,
    node_count: AtomicU32,
    name_blocks: AtomicU32,
    /// Between the parts of a path: `\` for scans made on Windows, `/` for the others.
    sep: u8,
}

fn new_block<T: Default>() -> Result<Box<[T]>, Full> {
    let mut v = Vec::new();
    v.try_reserve_exact(BLOCK).map_err(|_| Full)?;
    v.resize_with(BLOCK, T::default);
    Ok(v.into_boxed_slice())
}

fn block<T: Default>(table: &[OnceLock<Box<[T]>>], b: usize) -> Result<&[T], Full> {
    let cell = table.get(b).ok_or(Full)?;
    if cell.get().is_none() {
        // Another thread may be faster; then its block is used and this one is dropped.
        let _ = cell.set(new_block()?);
    }
    cell.get().map(|b| &**b).ok_or(Full)
}

impl Store {
    /// A tree with only its top folder, whose name is the full path.
    pub fn new(root: &[u8], sep: u8) -> Self {
        let table = || (0..MAX_BLOCKS).map(|_| OnceLock::new()).collect();
        let s = Store {
            nodes: table(),
            names: (0..MAX_BLOCKS).map(|_| OnceLock::new()).collect(),
            node_count: AtomicU32::new(0),
            name_blocks: AtomicU32::new(0),
            sep,
        };
        let name_len = root.len().min(usize::from(u16::MAX)) as u16;
        let top = NewNode { name_len, flags: flag::DIR, ..NewNode::default() };
        s.add(NONE, &[top], root.into()).expect("an empty tree has room for one folder");
        s
    }

    fn node(&self, i: u32) -> &Node {
        let i = i as usize;
        &self.nodes[i / BLOCK].get().expect("nodes are created before their number is handed out")[i % BLOCK]
    }

    pub fn sep(&self) -> u8 {
        self.sep
    }
    pub fn count(&self) -> u32 {
        self.node_count.load(Acquire)
    }
    pub fn size(&self, i: u32) -> u64 {
        self.node(i).size.load(Relaxed)
    }
    pub fn alloc(&self, i: u32) -> u64 {
        self.node(i).alloc.load(Relaxed)
    }
    pub fn files(&self, i: u32) -> u32 {
        self.node(i).files.load(Relaxed)
    }
    pub fn dirs(&self, i: u32) -> u32 {
        self.node(i).dirs.load(Relaxed)
    }
    pub fn mtime(&self, i: u32) -> u32 {
        self.node(i).mtime.load(Relaxed)
    }
    pub fn flags(&self, i: u32) -> u16 {
        self.node(i).flags.load(Relaxed)
    }
    pub fn is_dir(&self, i: u32) -> bool {
        self.flags(i) & flag::DIR != 0
    }
    pub fn removed(&self, i: u32) -> bool {
        self.flags(i) & flag::REMOVED != 0
    }
    /// `NONE` for the top folder.
    pub fn parent(&self, i: u32) -> u32 {
        self.node(i).parent.load(Relaxed)
    }
    pub fn totals(&self, i: u32) -> Totals {
        Totals { size: self.size(i), alloc: self.alloc(i), files: self.files(i), dirs: self.dirs(i) }
    }

    pub fn name(&self, i: u32) -> &[u8] {
        let n = self.node(i);
        let b = n.name_block.load(Relaxed) as usize;
        let start = n.name_start.load(Relaxed) as usize;
        let text = self.names[b / BLOCK].get().and_then(|t| t[b % BLOCK].get());
        text.and_then(|t| t.get(start..start + usize::from(n.name_len.load(Relaxed)))).unwrap_or(&[])
    }

    /// Numbers of the children, removed ones included.
    pub fn child_range(&self, i: u32) -> std::ops::Range<u32> {
        // One atomic value, so a reader never sees half of a change.
        let k = self.node(i).kids.load(Acquire);
        let first = k as u32;
        first..first + (k >> 32) as u32
    }
    pub fn children(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        self.child_range(i).filter(|c| !self.removed(*c))
    }

    /// Adds neighbouring nodes that share one text block, and shows them as the children of `parent`.
    /// Does not touch any totals. Returns the number of the first one.
    pub fn add(&self, parent: u32, new: &[NewNode], names: Box<[u8]>) -> Result<u32, Full> {
        let first = self.reserve(new.len())?;
        let name_block = self.add_names(names)?;
        for (k, n) in new.iter().enumerate() {
            self.fill(first + k as u32, parent, name_block, n);
        }
        if parent != NONE {
            self.publish(parent, first, new.len() as u32);
        }
        Ok(first)
    }

    pub(super) fn reserve(&self, n: usize) -> Result<u32, Full> {
        let n = u32::try_from(n).map_err(|_| Full)?;
        let limit = (BLOCK * MAX_BLOCKS) as u32;
        let first = self.node_count.try_update(AcqRel, Acquire, |at| at.checked_add(n).filter(|end| *end <= limit)).map_err(|_| Full)?;
        if n > 0 {
            for b in first as usize / BLOCK..=(first + n - 1) as usize / BLOCK {
                block(&self.nodes, b)?;
            }
        }
        Ok(first)
    }

    pub(super) fn add_names(&self, names: Box<[u8]>) -> Result<u32, Full> {
        let b = self.name_blocks.fetch_add(1, Relaxed);
        let _ = block(&self.names, b as usize / BLOCK)?[b as usize % BLOCK].set(names);
        Ok(b)
    }

    pub(super) fn fill(&self, i: u32, parent: u32, name_block: u32, n: &NewNode) {
        let to = self.node(i);
        to.size.store(n.size, Relaxed);
        to.alloc.store(n.alloc, Relaxed);
        to.mtime.store(n.mtime, Relaxed);
        to.parent.store(parent, Relaxed);
        to.files.store(n.files, Relaxed);
        to.dirs.store(n.dirs, Relaxed);
        to.name_block.store(name_block, Relaxed);
        to.name_start.store(n.name_start, Relaxed);
        to.name_len.store(n.name_len, Relaxed);
        to.flags.store(n.flags, Relaxed);
    }

    pub(super) fn publish(&self, parent: u32, first: u32, n: u32) {
        self.node(parent).kids.store(u64::from(n) << 32 | u64::from(first), Release);
    }

    pub fn set_flag(&self, i: u32, f: u16) {
        self.node(i).flags.fetch_or(f, Relaxed);
    }
    pub fn clear_flag(&self, i: u32, f: u16) {
        self.node(i).flags.fetch_and(!f, Relaxed);
    }
    pub fn take_alloc(&self, i: u32) -> u64 {
        self.node(i).alloc.swap(0, Relaxed)
    }

    /// `dir` and every folder above it.
    pub fn up(&self, dir: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::successors((dir != NONE).then_some(dir), |i| Some(self.parent(*i)).filter(|p| *p != NONE))
    }

    pub fn add_totals(&self, dir: u32, t: Totals, newest: u32) {
        for i in self.up(dir) {
            let n = self.node(i);
            n.size.fetch_add(t.size, Relaxed);
            n.alloc.fetch_add(t.alloc, Relaxed);
            n.files.fetch_add(t.files, Relaxed);
            n.dirs.fetch_add(t.dirs, Relaxed);
            n.mtime.fetch_max(newest, Relaxed);
        }
    }

    pub fn sub_totals(&self, dir: u32, t: Totals) {
        for i in self.up(dir) {
            let n = self.node(i);
            n.size.fetch_sub(t.size, Relaxed);
            n.alloc.fetch_sub(t.alloc, Relaxed);
            n.files.fetch_sub(t.files, Relaxed);
            n.dirs.fetch_sub(t.dirs, Relaxed);
        }
    }

    /// Empties a folder before it is scanned again.
    pub fn detach_children(&self, dir: u32) {
        self.publish(dir, 0, 0);
        self.sub_totals(dir, self.totals(dir));
    }

    /// Takes an item out of the tree after it was deleted from disk.
    pub fn remove(&self, i: u32) {
        let parent = self.parent(i);
        if self.removed(i) || parent == NONE {
            return;
        }
        self.set_flag(i, flag::REMOVED);
        let mut t = self.totals(i);
        if self.is_dir(i) {
            t.dirs += 1;
        } else {
            t.files = 1;
        }
        self.sub_totals(parent, t);
    }

    /// Full path in the bytes of the system the scan was made on.
    pub fn path(&self, i: u32) -> Vec<u8> {
        let mut chain: Vec<u32> = self.up(i).collect();
        chain.reverse();
        let mut out = Vec::with_capacity(chain.iter().map(|n| self.name(*n).len() + 1).sum());
        for n in chain {
            if !out.is_empty() && out.last() != Some(&self.sep) {
                out.push(self.sep);
            }
            out.extend_from_slice(self.name(n));
        }
        out
    }

    pub fn show_name(&self, i: u32) -> std::borrow::Cow<'_, str> {
        super::text::show(self.name(i))
    }
    pub fn show_path(&self, i: u32) -> String {
        super::text::show(&self.path(i)).into_owned()
    }

    /// Windows and macOS treat `A` and `a` as the same name. Scans with `/` are compared exactly.
    pub fn same_name(&self, a: &[u8], b: &[u8]) -> bool {
        if self.sep == b'\\' { same_ignoring_case(a, b) } else { a == b }
    }

    pub fn find_child(&self, dir: u32, want: &[u8]) -> Option<u32> {
        self.children(dir).find(|c| self.same_name(self.name(*c), want))
    }

    pub fn find_path(&self, path: &[u8]) -> Option<u32> {
        let root = self.name(0);
        let (head, rest) = path.split_at_checked(root.len())?;
        if !self.same_name(head, root) {
            return None;
        }
        if !rest.is_empty() && rest[0] != self.sep && root.last() != Some(&self.sep) {
            return None;
        }
        rest.split(|c| *c == self.sep).filter(|p| !p.is_empty()).try_fold(0, |at, part| self.find_child(at, part))
    }

    /// Visits `top` and everything below it. The visitor returns false to stop early.
    pub fn walk(&self, top: u32, mut visit: impl FnMut(u32) -> bool) -> bool {
        if self.removed(top) {
            return true;
        }
        if !visit(top) {
            return false;
        }
        let mut stack = vec![top];
        while let Some(d) = stack.pop() {
            for i in self.child_range(d) {
                let f = self.flags(i);
                if f & flag::REMOVED != 0 {
                    continue;
                }
                if !visit(i) {
                    return false;
                }
                if f & flag::DIR != 0 {
                    stack.push(i);
                }
            }
        }
        true
    }
}
