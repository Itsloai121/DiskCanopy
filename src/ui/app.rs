//! The state behind the window. Knows nothing about real windows: the outside world is reached
//! through [`Host`], so tests can drive every screen.
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::core::analysis::{Breakdown, Metric, OwnerRow};
use crate::core::compare::Comparison;
use crate::core::dupes;
use crate::core::history::Point;
use crate::core::scan::Scan;
use crate::core::store::{NONE, Store};
use crate::core::text::{Unit, format_count, format_size};
use crate::core::treemap::Treemap;
use crate::sys::Volume;

use super::canvas::{R, r};
use super::edit::Edit;
use super::overlay::Overlay;
use super::settings::Settings;
use super::theme::{DARK, LIGHT, Theme};

pub const ROW_H: f32 = 26.0;
pub const HEAD_H: f32 = 28.0;
/// Rows listed per folder; beyond this, search is the better tool.
pub const MAX_ROWS: usize = 20_000;

/// What only a real window can do.
pub trait Host {
    /// Hands a path to another program. Called on a background thread.
    fn outside(&self) -> Opener;
    fn properties(&self, path: &[u8]);
    /// Explorer's menu. Returns when it is closed.
    fn shell_menu(&self, path: &[u8]) -> Result<(), String>;
    fn explorer_menu_installed(&self) -> bool;
    fn set_explorer_menu(&self, on: bool) -> Result<(), String>;
    fn copy(&self, text: String) -> Result<(), String>;
    fn paste(&self) -> Option<String>;
    /// Asks for a file or folder; `then` is called later through `post`, only if one was chosen.
    fn ask_path(&self, ask: AskPath, post: Post, then: Then);
    /// Moves to the trash or deletes for good. Runs on a background thread.
    fn remover(&self) -> Remover;
    fn volumes(&self) -> fn() -> Vec<Volume>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outside {
    Open,
    Reveal,
    Terminal,
}

pub type Then = Box<dyn FnOnce(&mut App, PathBuf) + Send>;
pub type Opener = Arc<dyn Fn(Outside, &[u8]) -> Result<(), String> + Send + Sync>;
pub type Remover = Arc<dyn Fn(&[Vec<u8>], bool) -> Result<(), String> + Send + Sync>;

/// Paths of the open folders and of the selected item.
pub type Reopen = (Vec<Vec<u8>>, Option<Vec<u8>>);

pub struct AskPath {
    pub kind: AskKind,
    pub title: &'static str,
    /// Description and ending of each allowed type.
    pub types: &'static [(&'static str, &'static str)],
    pub name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AskKind {
    Folder,
    Open,
    Save,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum View {
    #[default]
    Map,
    Chart,
    Details,
    Types,
    Ages,
    Top,
    Owners,
    History,
    Dupes,
    Search,
}

impl View {
    pub const ALL: [View; 10] =
        [View::Map, View::Chart, View::Details, View::Types, View::Ages, View::Top, View::Owners, View::History, View::Dupes, View::Search];
}

/// Columns of the tree and of the lists.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Col {
    Name,
    Size,
    Alloc,
    Percent,
    Files,
    Dirs,
    Modified,
    Change,
    Kind,
    Share,
    Folder,
    Type,
    Owner,
    Scanned,
}

/// What a click or the mouse pointer can hit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    Scan,
    StopRefresh,
    Metric(Metric),
    Unit,
    Expand,
    Export,
    Theme,
    More,
    Search,
    ClearSearch,
    Up,
    Crumb(u32),
    Tab(View),
    TreeRow(usize),
    TreeChevron(usize),
    TreeHead(Col),
    TableRow(usize),
    TableCheck(usize),
    TableHead(Col),
    Splitter,
    TreeBar,
    TableBar,
    Drive(usize),
    Card(usize),
    Pick,
    OpenSaved,
    Map,
    Donut(bool),
    ChartItem(usize),
    OwnersStart,
    DupStart,
    DupMin,
    DupSelect,
    DeletePicked,
    StopCompare,
    HistoryPlot(Option<usize>),
    ToastClose,
    MenuItem(usize),
    DialogButton(usize),
    DialogField,
    DialogRemove(usize),
    /// Outside an open menu or dialog.
    Shade,
    Inert,
}

#[derive(Clone, Debug)]
pub struct Hot {
    pub r: R,
    pub id: Id,
    pub tip: String,
}

/// An item of one of the scans.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Ref {
    pub scan: u32,
    pub node: u32,
}

/// One scan in the tree.
pub struct Entry {
    pub id: u32,
    pub scan: Arc<Scan>,
    /// Loaded from a file.
    pub saved: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct TreeRow {
    pub at: Ref,
    pub depth: u32,
    /// "12 files": the loose files of `at`.
    pub group: bool,
    pub open: bool,
    pub can_open: bool,
    pub size: u64,
    pub alloc: u64,
    pub files: u32,
    /// More than 0: "N more files" at the end of a very long list.
    pub hidden: u32,
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Scroller {
    pub pos: f32,
    pub target: f32,
    pub content: f32,
    pub view: f32,
}

impl Scroller {
    pub fn limit(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }
    pub fn by(&mut self, d: f32) {
        self.target = (self.target + d).clamp(0.0, self.limit());
    }
    pub fn jump(&mut self, p: f32) {
        self.target = p.clamp(0.0, self.limit());
        self.pos = self.target;
    }
    /// The space for the content, known while painting.
    pub fn set_view(&mut self, view: f32) {
        self.view = view;
        self.set_content(self.content);
    }
    pub fn show(&mut self, top: f32, height: f32) {
        if self.view <= 0.0 {
            return; // never painted yet
        }
        if top < self.target {
            self.target = top;
        } else if top + height > self.target + self.view {
            self.target = top + height - self.view;
        }
        self.target = self.target.clamp(0.0, self.limit());
    }
    pub fn set_content(&mut self, content: f32) {
        self.content = content;
        self.target = self.target.clamp(0.0, self.limit());
        self.pos = self.pos.clamp(0.0, self.limit());
    }
    /// The movable part of the bar.
    pub fn thumb(&self, track: R) -> R {
        let h = (track.h * self.view / self.content.max(1.0)).max(28.0).min(track.h);
        let part = if self.limit() > 0.0 { self.pos / self.limit() } else { 0.0 };
        r(track.x, track.y + (track.h - h) * part, track.w, h)
    }
}

/// One row of the list on the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub node: u32,
    /// Into the types, owners, duplicate groups or history.
    pub index: usize,
    pub header: bool,
    pub hidden: u32,
}

impl Line {
    pub fn node(node: u32) -> Self {
        Line { node, index: 0, header: false, hidden: 0 }
    }
    pub fn index(index: usize) -> Self {
        Line { node: NONE, index, header: false, hidden: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct ChartPart {
    /// NONE = the loose files of the folder, or the rest.
    pub node: u32,
    pub name: String,
    pub value: u64,
}

#[derive(Default)]
pub struct Chart {
    pub of: Option<(Ref, Metric, u64)>,
    /// Largest first.
    pub parts: Vec<ChartPart>,
    pub rest: u64,
    pub rest_count: usize,
    pub total: u64,
    /// What each drawn part stands for.
    pub shown: Vec<u32>,
}

#[derive(Default)]
pub struct MapState {
    pub map: Option<Arc<Treemap>>,
    pub scan: u32,
    pub metric: Metric,
    pub dark: bool,
    pub want: (usize, usize),
    pub busy: bool,
    pub stale: bool,
    pub pick: Option<u32>,
    pub area: R,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Job {
    Breakdown,
    Map,
    Search,
    Owners,
    Dupes,
    File,
    Drives,
}

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub until: Instant,
}

pub type Call = Box<dyn FnOnce(&mut App) + Send>;

/// Sends work from other threads back to the window.
#[derive(Clone)]
pub struct Post {
    calls: Sender<Call>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Post {
    pub fn call(&self, f: impl FnOnce(&mut App) + Send + 'static) {
        if self.calls.send(Box::new(f)).is_ok() {
            (self.wake)();
        }
    }
}

pub struct App {
    pub host: Box<dyn Host>,
    pub post: Post,
    calls: Receiver<Call>,
    /// The window must be painted again.
    pub dirty: bool,
    pub theme: &'static Theme,
    pub system_dark: bool,
    pub settings: Settings,
    pub data_dir: PathBuf,

    pub hots: Vec<Hot>,
    pub hover: Option<Hot>,
    pub hover_since: Instant,
    pub mouse: Option<(f32, f32)>,
    pub mods: super::input::Mods,
    pub drag: Option<Id>,
    pub drag_offset: f32,
    pub animating: bool,
    pub last_frame: Option<Instant>,
    pub started: Instant,

    pub scans: Vec<Entry>,
    pub next_id: u32,
    pub drives: Vec<Volume>,
    drives_busy: bool,
    pub sel: Option<Ref>,
    pub back: Vec<Ref>,
    /// Opened folders; true = the group of loose files.
    pub open: HashSet<(Ref, bool)>,
    pub rows: Vec<TreeRow>,
    pub tree_sort: (Col, bool), // true = largest first
    pub tree_scroll: Scroller,
    pub tree_body: R,
    pub tree_track: R,
    pub tree_focus: bool,
    pub typed: (String, Instant),
    /// Folders to open again and the item to select again after a refresh, by path.
    pub reopen: HashMap<u32, Reopen>,

    pub view: View,
    pub lines: Vec<Line>,
    pub sort: HashMap<View, (Col, bool)>,
    pub table_scroll: Scroller,
    pub table_body: R,
    pub table_track: R,
    pub focus_line: Option<usize>,
    pub anchor_line: Option<usize>,
    pub picked: BTreeSet<usize>,

    pub breakdown: Breakdown,
    pub breakdown_of: Option<Ref>,
    pub breakdown_busy: bool,
    pub map: MapState,
    pub chart: Chart,
    /// Grows whenever the numbers may have changed.
    pub version: u64,

    pub search: Edit,
    pub search_focus: bool,
    pub search_due: Option<Instant>,
    pub search_rect: R,
    /// Where the next letter goes, for the input method's own window.
    pub caret: R,
    /// What was searched for last.
    pub searched: String,
    pub search_error: String,
    pub results: Vec<u32>,
    pub results_of: Option<Ref>,
    pub search_busy: bool,

    pub owners: Vec<OwnerRow>,
    pub owners_of: Option<Ref>,
    pub owners_busy: bool,
    pub owners_done: Arc<AtomicU64>,

    pub dupes: Vec<dupes::Group>,
    pub dupes_of: Option<Ref>,
    pub dupes_busy: bool,
    pub dupes_progress: Arc<dupes::Progress>,

    pub history: Vec<Point>,
    pub compare: Option<(u32, Comparison)>,

    pub overlay: Option<Overlay>,
    pub toast: Option<Toast>,
    pub last_live: Instant,
    pub next_live: Option<Instant>,
    pub next_drives: Instant,
    pub removing: bool,

    jobs: HashMap<Job, Arc<AtomicU64>>,
    jobs_running: Arc<AtomicUsize>,
}

const LIVE: Duration = Duration::from_millis(150);
const DRIVES: Duration = Duration::from_secs(5);
pub const TIP_DELAY: Duration = Duration::from_millis(450);

impl App {
    /// `wake` makes the window's thread call [`App::pump`] soon.
    pub fn new(host: Box<dyn Host>, data_dir: PathBuf, system_dark: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let settings = Settings::load(&data_dir.join("settings.ini"));
        let (send, calls) = channel();
        let now = Instant::now();
        let sort = View::ALL.map(|v| {
            let by = if matches!(v, View::Dupes | View::History | View::Map) { Col::Name } else { Col::Size };
            (v, (by, true))
        });
        let mut app = App {
            host,
            post: Post { calls: send, wake },
            calls,
            dirty: true,
            theme: &DARK,
            system_dark,
            view: settings.view,
            settings,
            data_dir,
            hots: Vec::new(),
            hover: None,
            hover_since: now,
            mouse: None,
            mods: Default::default(),
            drag: None,
            drag_offset: 0.0,
            animating: false,
            last_frame: None,
            started: now,
            scans: Vec::new(),
            next_id: 0,
            drives: Vec::new(),
            drives_busy: false,
            sel: None,
            back: Vec::new(),
            open: HashSet::new(),
            rows: Vec::new(),
            tree_sort: (Col::Size, true),
            tree_scroll: Scroller::default(),
            tree_body: R::default(),
            tree_track: R::default(),
            tree_focus: true,
            typed: (String::new(), now),
            reopen: HashMap::new(),
            lines: Vec::new(),
            sort: sort.into(),
            table_scroll: Scroller::default(),
            table_body: R::default(),
            table_track: R::default(),
            focus_line: None,
            anchor_line: None,
            picked: BTreeSet::new(),
            breakdown: Breakdown::default(),
            breakdown_of: None,
            breakdown_busy: false,
            map: MapState { stale: true, ..MapState::default() },
            chart: Chart::default(),
            version: 1,
            search: Edit::default(),
            search_focus: false,
            search_due: None,
            search_rect: R::default(),
            caret: R::default(),
            searched: String::new(),
            search_error: String::new(),
            results: Vec::new(),
            results_of: None,
            search_busy: false,
            owners: Vec::new(),
            owners_of: None,
            owners_busy: false,
            owners_done: Arc::default(),
            dupes: Vec::new(),
            dupes_of: None,
            dupes_busy: false,
            dupes_progress: Arc::default(),
            history: Vec::new(),
            compare: None,
            overlay: None,
            toast: None,
            last_live: now,
            next_live: None,
            next_drives: now + DRIVES,
            removing: false,
            jobs: HashMap::new(),
            jobs_running: Arc::default(),
        };
        app.apply_theme();
        app.refresh_drives();
        app
    }

    // ---- Small helpers -------------------------------------------------------------------------

    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    pub fn entry(&self, id: u32) -> Option<&Entry> {
        self.scans.iter().find(|e| e.id == id)
    }
    /// The scan that holds the selected item.
    pub fn current(&self) -> Option<&Entry> {
        self.entry(self.sel?.scan)
    }
    pub fn scan_of(&self, id: u32) -> Option<Arc<Scan>> {
        self.entry(id).map(|e| e.scan.clone())
    }
    pub fn current_scan(&self) -> Option<Arc<Scan>> {
        self.scan_of(self.sel?.scan)
    }

    /// The folder itself, or the folder a file is in.
    pub fn folder_of(&self, at: Ref) -> Option<Ref> {
        let e = self.entry(at.scan)?;
        let s: &Store = e.scan.store();
        let node = if s.is_dir(at.node) { at.node } else { s.parent(at.node) };
        Some(Ref { node, ..at })
    }
    pub fn folder(&self) -> Option<Ref> {
        self.folder_of(self.sel?)
    }

    pub fn path_of(&self, at: Ref) -> Option<Vec<u8>> {
        Some(self.entry(at.scan)?.scan.store().path(at.node))
    }

    pub fn metric_text(&self, v: u64) -> String {
        if self.settings.metric == Metric::Files { format_count(v) } else { self.size_text(v) }
    }
    pub fn size_text(&self, v: u64) -> String {
        format_size(v, self.settings.unit)
    }
    pub fn unit(&self) -> Unit {
        self.settings.unit
    }

    pub fn is_hot(&self, id: Id) -> bool {
        self.hover.as_ref().is_some_and(|h| h.id == id)
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), false);
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), true);
    }
    fn show_toast(&mut self, text: String, error: bool) {
        let time = Duration::from_millis(if error { 9000 } else { 4500 });
        self.toast = Some(Toast { text, error, until: Instant::now() + time });
        self.redraw();
    }
    pub fn report(&mut self, r: Result<(), String>, done: &str) {
        match r {
            Ok(()) => self.toast(done),
            Err(e) => self.error(e),
        }
    }

    pub fn apply_theme(&mut self) {
        let dark = self.settings.theme.dark(self.system_dark);
        self.theme = if dark { &DARK } else { &LIGHT };
        self.redraw();
    }

    // ---- Background work -----------------------------------------------------------------------

    /// Runs `work` on its own thread and then the closure it returns on the window's thread. A new
    /// job of the same kind makes the older one stop and its result is thrown away.
    pub fn launch<F>(&mut self, kind: Job, work: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> Option<F> + Send + 'static)
    where
        F: FnOnce(&mut App) + Send + 'static,
    {
        struct Running(Arc<AtomicUsize>);
        impl Drop for Running {
            fn drop(&mut self) {
                self.0.fetch_sub(1, AcqRel);
            }
        }
        let latest = self.jobs.entry(kind).or_default().clone();
        let mine = latest.fetch_add(1, AcqRel) + 1;
        self.jobs_running.fetch_add(1, AcqRel);
        let running = Running(self.jobs_running.clone());
        let post = self.post.clone();
        let job = move || {
            let old = || latest.load(Relaxed) != mine;
            if let Some(apply) = work(&old).filter(|_| !old()) {
                let latest = latest.clone();
                post.call(move |app| {
                    if latest.load(Acquire) == mine {
                        apply(app);
                    }
                });
            }
            drop(running);
        };
        if std::thread::Builder::new().name(format!("{kind:?}")).spawn(job).is_err() {
            self.error("The computer has no room for another task right now.");
        }
    }

    pub fn cancel_job(&mut self, kind: Job) {
        self.jobs.entry(kind).or_default().fetch_add(1, AcqRel);
    }
    pub fn jobs_running(&self) -> usize {
        self.jobs_running.load(Acquire)
    }

    /// Runs what other threads have sent.
    pub fn pump(&mut self) {
        while let Ok(call) = self.calls.try_recv() {
            call(self);
        }
    }

    pub fn refresh_drives(&mut self) {
        // A network drive that does not answer must not collect more and more waiting threads.
        if std::mem::replace(&mut self.drives_busy, true) {
            return;
        }
        let list = self.host.volumes();
        self.launch(Job::Drives, move |_| {
            let v = list();
            Some(move |a: &mut App| {
                let look =
                    |v: &[Volume]| v.iter().map(|d| (d.root.clone(), d.label.clone(), format_size(d.free, Unit::Auto))).collect::<Vec<_>>();
                if look(&v) != look(&a.drives) {
                    a.redraw();
                }
                a.drives = v;
                a.drives_busy = false;
            })
        });
    }

    /// Follow running work on the screen.
    pub fn start_live(&mut self) {
        self.next_live.get_or_insert_with(|| Instant::now() + LIVE);
    }

    /// Does everything whose time has come. `visible` is false while the window is minimised.
    pub fn tick(&mut self, now: Instant, visible: bool) {
        if self.search_due.is_some_and(|t| now >= t) {
            self.run_search();
        }
        if self.toast.as_ref().is_some_and(|t| now >= t.until) {
            self.toast = None;
            self.redraw();
        }
        if self.next_live.is_some_and(|t| now >= t) {
            let scanning = self.scans.iter().any(|e| e.scan.running());
            self.next_live = (scanning || self.owners_busy || self.dupes_busy).then(|| now + LIVE);
            if visible {
                self.follow_scans(scanning, now);
            }
        }
        if now >= self.next_drives {
            self.next_drives = now + DRIVES;
            if visible {
                self.refresh_drives();
            }
        }
        if self.tip_waiting() && now >= self.hover_since + TIP_DELAY {
            self.redraw();
        }
    }

    fn follow_scans(&mut self, scanning: bool, now: Instant) {
        if scanning {
            self.rebuild_tree();
            // Charts are heavier than numbers, so they follow at a slower pace.
            let mine = self.current().is_some_and(|e| e.scan.running());
            if mine && now - self.last_live > Duration::from_millis(1500) && !self.breakdown_busy && !self.map.busy {
                self.last_live = now;
                self.refresh_view(true);
            }
        }
        self.redraw();
    }

    /// The pointer rests on something whose help text is not shown yet.
    pub fn tip_waiting(&self) -> bool {
        self.hover.as_ref().is_some_and(|h| !h.tip.is_empty()) && self.last_frame.is_none_or(|t| t < self.hover_since + TIP_DELAY)
    }

    /// When [`App::tick`] has something to do again.
    pub fn next_tick(&self) -> Instant {
        let tip = self.tip_waiting().then(|| self.hover_since + TIP_DELAY);
        let toast = self.toast.as_ref().map(|t| t.until);
        [self.search_due, toast, self.next_live, tip].into_iter().flatten().fold(self.next_drives, Instant::min)
    }

    /// Before the window goes away.
    pub fn shut_down(&mut self) {
        self.save_settings();
        for j in self.jobs.values() {
            j.fetch_add(1, AcqRel);
        }
        self.scans.iter().for_each(|e| e.scan.cancel());
    }

    pub fn save_settings(&mut self) {
        self.settings.view = if self.view == View::Search { View::Map } else { self.view };
        let file = self.data_dir.join("settings.ini");
        if let Err(e) = std::fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string()).and_then(|()| self.settings.save(&file)) {
            self.error(e);
        }
    }
}
