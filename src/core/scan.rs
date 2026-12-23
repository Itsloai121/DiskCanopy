//! Runs a scan on background threads and fills a [`Store`].
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use super::store::{NONE, NewNode, Store, Totals, flag};
use super::text::{lower, show, unix_now, wildcard_match};
use crate::sys::{self, ListError, Volume};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum State {
    Idle,
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Clone, Default)]
pub struct Options {
    /// 0 picks a number that fits the drive.
    pub threads: usize,
    /// Wildcards on the name, or on the full path when they contain a path separator.
    pub excludes: Vec<String>,
}

#[derive(Clone, Default)]
struct Info {
    method: String,
    error: String,
    volume: Volume,
}

struct HardLink {
    id: u64,
    node: u32,
}

#[derive(Default)]
struct Queue {
    dirs: Vec<u32>,
    /// Folders that are waiting or being read. The scan is over when this reaches zero.
    open: usize,
}

pub struct Scan {
    root: Vec<u8>,
    store: Store,
    options: Options,
    excludes: Vec<String>, // lower case
    state: AtomicU8,
    cancel: AtomicBool,
    current: AtomicU32,
    started: Mutex<Instant>,
    millis: AtomicU64,
    finished_at: AtomicU32,
    info: Mutex<Info>,
    queue: Mutex<Queue>,
    wake: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
    pub denied: AtomicU64,
    pub excluded: AtomicU64,
    pub hard_links: AtomicU64,
}

/// A panic elsewhere must not take the scan down with it; the data behind these locks stays valid.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Scan {
    /// `root` is a full path, see [`sys::full_path`].
    pub fn new(root: &[u8], options: Options) -> Arc<Self> {
        let s = Self::empty(root, sys::SEP, options);
        lock(&s.info).volume = sys::volume_of(root);
        Arc::new(s)
    }

    /// A finished scan with only its top folder, to be filled from a file.
    pub(super) fn empty(root: &[u8], sep: u8, options: Options) -> Self {
        Scan {
            root: root.to_vec(),
            store: Store::new(root, sep),
            excludes: options.excludes.iter().map(|p| lower(p)).collect(),
            options,
            state: AtomicU8::new(State::Idle as u8),
            cancel: AtomicBool::new(false),
            current: AtomicU32::new(0),
            started: Mutex::new(Instant::now()),
            millis: AtomicU64::new(0),
            finished_at: AtomicU32::new(0),
            info: Mutex::default(),
            queue: Mutex::default(),
            wake: Condvar::new(),
            thread: Mutex::new(None),
            denied: AtomicU64::new(0),
            excluded: AtomicU64::new(0),
            hard_links: AtomicU64::new(0),
        }
    }

    /// Scans everything (`top` = 0) or one folder of a finished scan again.
    /// `on_done` runs on the scan thread.
    pub fn start(self: &Arc<Self>, top: u32, on_done: impl FnOnce() + Send + 'static) {
        if self.running() {
            return;
        }
        self.wait();
        self.cancel.store(false, Release);
        *lock(&self.started) = Instant::now();
        self.set_state(State::Running);
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("scan".into()).spawn(move || {
            me.run(top);
            on_done();
        });
        match spawned {
            Ok(t) => *lock(&self.thread) = Some(t),
            Err(e) => {
                self.fail(format!("Could not start the scan: {e}."));
                self.set_state(State::Failed);
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Release);
        let _guard = lock(&self.queue);
        self.wake.notify_all();
    }

    pub fn wait(&self) {
        let t = lock(&self.thread).take();
        if let Some(t) = t {
            let _ = t.join();
        }
    }

    pub fn state(&self) -> State {
        match self.state.load(Acquire) {
            0 => State::Idle,
            1 => State::Running,
            2 => State::Done,
            3 => State::Cancelled,
            _ => State::Failed,
        }
    }
    fn set_state(&self, s: State) {
        self.state.store(s as u8, Release);
    }
    pub fn running(&self) -> bool {
        self.state() == State::Running
    }
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
    pub fn root(&self) -> &[u8] {
        &self.root
    }
    pub fn show_root(&self) -> String {
        show(&self.root).into_owned()
    }
    pub fn store(&self) -> &Store {
        &self.store
    }
    pub fn seconds(&self) -> f64 {
        if self.running() { lock(&self.started).elapsed().as_secs_f64() } else { self.millis.load(Relaxed) as f64 / 1000.0 }
    }
    pub fn finished_at(&self) -> u32 {
        self.finished_at.load(Relaxed)
    }
    pub fn current_path(&self) -> String {
        self.store.show_path(self.current.load(Relaxed))
    }
    pub fn method(&self) -> String {
        lock(&self.info).method.clone()
    }
    pub fn error(&self) -> String {
        lock(&self.info).error.clone()
    }
    pub fn volume(&self) -> Volume {
        lock(&self.info).volume.clone()
    }
    pub fn set_volume(&self, v: Volume) {
        lock(&self.info).volume = v;
    }

    pub fn mark_loaded(&self, method: &str, when: u32, millis: u64) {
        lock(&self.info).method = method.into();
        self.finished_at.store(when, Relaxed);
        self.millis.store(millis, Relaxed);
        self.set_state(State::Done);
    }

    fn fail(&self, message: String) {
        let mut info = lock(&self.info);
        if info.error.is_empty() {
            info.error = message;
        }
        drop(info);
        self.cancel();
    }

    fn run(&self, top: u32) {
        let t0 = Instant::now();
        sys::prepare_scan();
        self.denied.store(0, Relaxed);
        if top == 0 {
            self.excluded.store(0, Relaxed);
            self.hard_links.store(0, Relaxed);
        }
        lock(&self.info).error.clear();
        if !self.store.child_range(top).is_empty() {
            self.store.detach_children(top);
        }
        self.store.clear_flag(top, flag::DENIED);
        self.walk(top);

        self.millis.store(t0.elapsed().as_millis() as u64, Relaxed);
        self.finished_at.store(unix_now(), Relaxed);
        let v = sys::volume_of(&self.root);
        let mut info = lock(&self.info);
        if v.total > 0 {
            info.volume = v;
        }
        let failed = !info.error.is_empty();
        drop(info);
        self.set_state(if failed {
            State::Failed
        } else if self.cancelled() {
            State::Cancelled
        } else {
            State::Done
        });
    }

    fn pick_threads(&self) -> usize {
        if self.options.threads > 0 {
            return self.options.threads;
        }
        let cores = std::thread::available_parallelism().map_or(2, usize::from).max(2);
        let volume = lock(&self.info).volume.clone();
        if volume.remote {
            cores.min(8)
        } else if sys::is_rotational(&self.root) {
            4 // more would only make the disk heads jump
        } else {
            cores.min(12) // measured: opening folders stops scaling around here
        }
    }

    fn walk(&self, top: u32) {
        let threads = self.pick_threads();
        lock(&self.info).method = format!("{threads} threads");
        *lock(&self.queue) = Queue { dirs: vec![top], open: 1 };
        let mut links: Vec<HardLink> = std::thread::scope(|scope| {
            let pool: Vec<_> = (0..threads)
                .filter_map(|_| std::thread::Builder::new().name("scan worker".into()).spawn_scoped(scope, || self.work()).ok())
                .collect();
            if pool.is_empty() {
                self.fail("Could not start the scan threads.".into());
            }
            let results: Vec<_> = pool.into_iter().map(|t| t.join()).collect();
            if results.iter().any(Result::is_err) {
                self.fail("The scan stopped because of an internal error.".into());
            }
            results.into_iter().flatten().flatten().collect()
        });
        if !self.cancelled() {
            self.count_hard_links_once(&mut links);
        }
    }

    fn work(&self) -> Vec<HardLink> {
        /// Lets the other workers go home if this one panics.
        struct StopOnPanic<'a>(&'a Scan);
        impl Drop for StopOnPanic<'_> {
            fn drop(&mut self) {
                if std::thread::panicking() {
                    self.0.cancel();
                }
            }
        }
        let _guard = StopOnPanic(self);
        let mut lister = sys::Lister::new(&self.root);
        let mut links = Vec::new();
        let mut batch = Batch::default();
        loop {
            let dir = {
                let mut q = lock(&self.queue);
                loop {
                    if self.cancelled() || q.open == 0 {
                        return links;
                    }
                    if let Some(d) = q.dirs.pop() {
                        break d;
                    }
                    q = self.wake.wait(q).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let subdirs = self.list_folder(&mut lister, dir, &mut batch, &mut links);
            let mut q = lock(&self.queue);
            q.open += subdirs.len();
            q.open -= 1;
            let (none_left, new) = (q.open == 0, subdirs.len());
            q.dirs.extend(subdirs.into_iter().rev()); // so the first folder is taken first
            drop(q);
            if none_left || new > 1 {
                self.wake.notify_all();
            } else if new == 1 {
                self.wake.notify_one();
            }
        }
    }

    fn list_folder(&self, lister: &mut sys::Lister, dir: u32, batch: &mut Batch, links: &mut Vec<HardLink>) -> Vec<u32> {
        batch.clear();
        let path = self.store.path(dir);
        self.current.store(dir, Relaxed);
        let mut t = Totals::default();
        let mut newest = 0;
        let listed = lister.list(&path, dir == 0, &mut |e| {
            if !self.excludes.is_empty() && self.is_excluded(e.name, &path) {
                self.excluded.fetch_add(1, Relaxed);
                return !self.cancelled();
            }
            let Ok(name_len) = u16::try_from(e.name.len()) else { return true };
            let mut n = NewNode { mtime: e.mtime, name_start: batch.names.len() as u32, name_len, ..NewNode::default() };
            if e.link {
                n.flags |= flag::LINK;
            }
            if e.cloud {
                n.flags |= flag::CLOUD;
            }
            if e.dir {
                n.flags |= flag::DIR;
                t.dirs += 1;
            } else {
                n.size = e.size;
                n.alloc = e.alloc;
                t.size += e.size;
                t.alloc += e.alloc;
                t.files += 1;
                newest = newest.max(e.mtime);
                if e.id != 0 && e.alloc > 0 {
                    batch.links.push((e.id, batch.nodes.len() as u32));
                }
            }
            batch.names.extend_from_slice(e.name);
            batch.nodes.push(n);
            !self.cancelled()
        });
        match listed {
            Ok(()) => {}
            Err(e) if dir == 0 && batch.nodes.is_empty() => {
                let why = match e {
                    ListError::Denied => " (access denied).".into(),
                    ListError::Gone => ", because it does not exist.".into(),
                    ListError::Other(text) => format!(". {text}"),
                };
                self.fail(format!("Could not open {}{why}", self.show_root()));
                return Vec::new();
            }
            Err(ListError::Gone) => {} // deleted since its parent was listed
            Err(_) => {
                self.store.set_flag(dir, flag::DENIED);
                self.denied.fetch_add(1, Relaxed);
            }
        }
        if batch.nodes.is_empty() {
            return Vec::new();
        }
        let Ok(first) = self.store.add(dir, &batch.nodes, batch.names.as_slice().into()) else {
            self.fail("Not enough memory to hold the scan.".into());
            return Vec::new();
        };
        self.store.add_totals(dir, t, newest);
        links.extend(batch.links.iter().map(|(id, k)| HardLink { id: *id, node: first + k }));
        let follow = |n: &NewNode| n.flags & (flag::DIR | flag::LINK) == flag::DIR;
        (first..).zip(&batch.nodes).filter(|(_, n)| follow(n)).map(|(i, _)| i).collect()
    }

    fn is_excluded(&self, name: &[u8], parent: &[u8]) -> bool {
        let mut full = None;
        self.excludes.iter().any(|p| {
            if !p.contains(char::from(sys::SEP)) {
                return wildcard_match(p, &show(name));
            }
            let full = full.get_or_insert_with(|| show(&sys::join(parent, name)).into_owned());
            wildcard_match(p, full)
        })
    }

    /// Files with several names share one place on disk. Count that place once, always at the same
    /// name, so two scans of an unchanged disk give the same numbers.
    fn count_hard_links_once(&self, links: &mut [HardLink]) {
        links.sort_unstable_by_key(|l| (l.id, l.node));
        let mut dups = 0;
        for same in links.chunk_by(|a, b| a.id == b.id).filter(|g| g.len() > 1) {
            let paths: Vec<Vec<u8>> = same.iter().map(|l| self.store.path(l.node)).collect();
            let best = (0..same.len()).min_by_key(|k| (paths[*k].len(), &paths[*k])).unwrap_or(0);
            for (_, l) in same.iter().enumerate().filter(|(k, _)| *k != best) {
                let alloc = self.store.take_alloc(l.node);
                self.store.set_flag(l.node, flag::HARD_DUP);
                let parent = self.store.parent(l.node);
                debug_assert_ne!(parent, NONE);
                self.store.sub_totals(parent, Totals { alloc, ..Totals::default() });
                dups += 1;
            }
        }
        self.hard_links.fetch_add(dups, Relaxed);
    }
}

#[derive(Default)]
struct Batch {
    nodes: Vec<NewNode>,
    names: Vec<u8>,
    links: Vec<(u64, u32)>, // file id and position in `nodes`
}

impl Batch {
    fn clear(&mut self) {
        self.nodes.clear();
        self.names.clear();
        self.links.clear();
    }
}
