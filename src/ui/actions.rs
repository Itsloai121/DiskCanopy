//! What the app can be told to do: menus, opening and deleting files, export, saved scans.
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use crate::core::analysis::Metric;
use crate::core::compare::Comparison;
use crate::core::text::{Unit, format_count, format_date, format_size, show};
use crate::core::{report, snapshot};
use crate::sys;

use super::app::*;
use super::edit::Edit;
use super::input::Key;
use super::model::metric_col;
use super::overlay::{Dialog, Menu, Overlay};
use super::settings::ThemeChoice;

/// What a menu item or a dialog button does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Scan(Vec<u8>),
    PickFolder,
    OpenSaved,
    SetUnit(Unit),
    /// None opens every folder.
    Expand(Option<u32>),
    SetDupMin(u64),
    /// Which copy stays: the newest, the oldest, or None to tick nothing.
    Tick(Option<bool>),
    SaveScan,
    Compare,
    CloseScan(u32),
    EditExcludes,
    KeepHistory,
    ExplorerMenu(bool),
    SystemTheme,
    About,
    ExportFolders {
        files: bool,
    },
    ExportList,
    CopyList,
    Open(Vec<u8>),
    Reveal(Vec<u8>),
    Terminal(Vec<u8>),
    GoTo(Ref),
    Refresh(Ref),
    Copy(Vec<Vec<u8>>),
    Skip(Vec<u8>),
    Remove(Removal),
    /// Asked and answered with yes.
    RemoveNow(Removal),
    ShellMenu(Ref),
    Properties(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    pub scan: u32,
    pub nodes: Vec<u32>,
    pub permanent: bool,
}

const SCAN_FILE: &[(&str, &str)] = &[("DiskCanopy scan", "dcscan")];
const REPORTS: &[(&str, &str)] =
    &[("Spreadsheet (CSV)", "csv"), ("Web page (HTML), also for printing or PDF", "html"), ("Text", "txt"), ("XML", "xml")];
const DUP_SIZES: [u64; 7] = [1, 10 << 10, 100 << 10, 1 << 20, 10 << 20, 100 << 20, 1 << 30];

/// `Ctrl+C`, or `Cmd+C` on a Mac.
pub fn shortcut(key: &str) -> String {
    format!("{}+{key}", if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" })
}

/// A file name that every system accepts.
fn safe_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    match clean.trim_matches(['_', ' ', '.']) {
        "" => "scan".into(),
        s => s.chars().take(100).collect(),
    }
}

fn drive_name(v: &sys::Volume) -> String {
    let root = show(&v.root);
    let place = if cfg!(windows) { root.trim_end_matches('\\') } else { &root };
    match v.label.as_str() {
        "" if cfg!(windows) => format!("Local disk ({place})"),
        "" => place.into(),
        label => format!("{label} ({place})"),
    }
}

impl App {
    pub fn drive_name(&self, i: usize) -> String {
        drive_name(&self.drives[i])
    }

    /// A click on something that is not a row.
    pub fn command(&mut self, id: Id, at: (f32, f32)) {
        self.redraw();
        match id {
            Id::Scan => self.scan_menu(at),
            Id::StopRefresh => match self.current() {
                Some(e) if e.scan.running() => e.scan.cancel(),
                Some(e) => self.refresh(Ref { scan: e.id, node: 0 }),
                None => {}
            },
            Id::Metric(m) => self.set_metric(m),
            Id::Unit => self.menu(at, |app, m| {
                for (unit, name) in Unit::ALL.into_iter().zip(["Automatic", "Bytes", "KB", "MB", "GB", "TB"]) {
                    m.add(name, Action::SetUnit(unit)).check(app.settings.unit == unit);
                }
            }),
            Id::Expand => self.menu(at, |_, m| {
                m.add("Close everything", Action::Expand(Some(0)));
                for i in 1..=5 {
                    m.add(format!("Open {i} level{}", if i == 1 { "" } else { "s" }), Action::Expand(Some(i)));
                }
                m.gap();
                m.add("Open every folder", Action::Expand(None));
            }),
            Id::Export => self.export_menu(at),
            Id::Theme => {
                self.settings.theme = if self.theme.dark { ThemeChoice::Light } else { ThemeChoice::Dark };
                self.apply_theme();
            }
            Id::More => self.more_menu(at),
            Id::ClearSearch => {
                self.search.set("");
                self.run_search();
            }
            Id::Up => _ = self.key(Key::Backspace),
            Id::Crumb(node) => {
                if let Some(s) = self.sel {
                    self.go_to(Ref { node, ..s });
                }
            }
            Id::Tab(v) => self.set_view(v),
            Id::TreeHead(col) => {
                let (by, down) = self.tree_sort;
                self.tree_sort = (col, if by == col { !down } else { col != Col::Name });
                self.rebuild_tree();
            }
            Id::TableHead(col) => {
                let (by, down) = self.sort[&self.view];
                let numbers = self.columns().iter().any(|c| c.col == col && c.right);
                self.sort.insert(self.view, (col, if by == col { !down } else { numbers }));
                self.rebuild_lines();
            }
            Id::Drive(i) | Id::Card(i) => {
                if let Some(root) = self.drives.get(i).map(|d| d.root.clone()) {
                    self.start_scan(&root);
                }
            }
            Id::Pick => self.act(Action::PickFolder),
            Id::OpenSaved => self.act(Action::OpenSaved),
            Id::Donut(on) => self.settings.donut = on,
            Id::OwnersStart => self.start_owners(),
            Id::DupStart => self.start_duplicates(),
            Id::DupMin => self.menu(at, |app, m| {
                for size in DUP_SIZES {
                    let name = if size == 1 { "Any size".into() } else { format_size(size, Unit::Auto) };
                    m.add(name, Action::SetDupMin(size)).check(app.settings.dup_min == size);
                }
            }),
            Id::DupSelect => self.menu(at, |_, m| {
                m.add("Extra copies, keep the newest of each", Action::Tick(Some(true)));
                m.add("Extra copies, keep the oldest of each", Action::Tick(Some(false)));
                m.add("Nothing", Action::Tick(None));
            }),
            Id::DeletePicked => self.remove_picked(false),
            Id::StopCompare => {
                self.compare = None;
                if self.tree_sort.0 == Col::Change {
                    self.tree_sort = (Col::Size, true);
                }
                self.rebuild_tree();
                self.rebuild_lines();
            }
            Id::ToastClose => self.toast = None,
            _ => {}
        }
    }

    fn set_metric(&mut self, m: Metric) {
        self.settings.metric = m;
        if matches!(self.tree_sort.0, Col::Size | Col::Alloc | Col::Files | Col::Percent) {
            self.tree_sort = (metric_col(m), true);
        }
        self.rebuild_tree();
        self.rebuild_lines();
    }

    pub fn act(&mut self, a: Action) {
        self.redraw();
        match a {
            Action::Scan(root) => self.start_scan(&root),
            Action::PickFolder => {
                let ask = AskPath { kind: AskKind::Folder, title: "Choose a folder to scan", types: &[], name: String::new() };
                self.ask(ask, |a, folder| a.start_scan_at(folder.as_os_str()));
            }
            Action::OpenSaved => {
                let ask = AskPath { kind: AskKind::Open, title: "Open a saved scan", types: SCAN_FILE, name: String::new() };
                self.ask(ask, App::open_saved);
            }
            Action::SetUnit(u) => self.settings.unit = u,
            Action::Expand(levels) => self.expand_to(levels.unwrap_or(u32::MAX)),
            Action::SetDupMin(n) => self.settings.dup_min = n,
            Action::Tick(newest) => self.pick_duplicates(newest),
            Action::SaveScan => self.save_scan(),
            Action::Compare => self.compare_with(),
            Action::CloseScan(id) => self.close_scan(id),
            Action::EditExcludes => {
                let mut d = Dialog::new("Folders and files to skip");
                d.body.push("New scans leave these out. Use * and ? for unknown parts; a full path skips only that one place.".into());
                d.list = Some((self.settings.excludes.clone(), Edit::default()));
                d.buttons.push(("Done".into(), None));
                self.overlay = Some(Overlay::Dialog(d));
            }
            Action::KeepHistory => self.settings.keep_history = !self.settings.keep_history,
            Action::ExplorerMenu(on) => {
                let done = if on { "Added to the right-click menu of folders and drives" } else { "Removed from the right-click menu" };
                let r = self.host.set_explorer_menu(on);
                self.report(r, done);
            }
            Action::SystemTheme => {
                self.settings.theme = match self.settings.theme {
                    ThemeChoice::System if self.theme.dark => ThemeChoice::Dark,
                    ThemeChoice::System => ThemeChoice::Light,
                    _ => ThemeChoice::System,
                };
                self.apply_theme();
            }
            Action::About => self.about(),
            Action::ExportFolders { files } => self.export_folders(files),
            Action::ExportList => self.export_list(),
            Action::CopyList => {
                let text = report::table_text(&self.table());
                self.copy(text, "List copied");
            }
            Action::Open(p) => self.outside(Outside::Open, p),
            Action::Reveal(p) => self.outside(Outside::Reveal, p),
            Action::Terminal(p) => self.outside(Outside::Terminal, p),
            Action::GoTo(at) => self.go_to(at),
            Action::Refresh(at) => self.refresh(at),
            Action::Copy(paths) => {
                let all: Vec<_> = paths.iter().map(|p| show(p)).collect();
                self.copy(
                    all.join(if cfg!(windows) { "\r\n" } else { "\n" }),
                    if paths.len() == 1 { "Path copied" } else { "Paths copied" },
                );
            }
            Action::Skip(path) => {
                let path = show(&path).into_owned();
                if path.contains([';', '*', '?', '\n', '\r']) {
                    return self.error("This name has characters with a special meaning, so it cannot be skipped.");
                }
                if !self.settings.excludes.contains(&path) {
                    self.settings.excludes.push(path.clone());
                }
                self.save_settings();
                self.toast(format!("New scans will skip {path}. You can undo this in the More menu."));
            }
            Action::Remove(r) => self.ask_remove(r),
            Action::RemoveNow(r) => self.remove_now(r),
            Action::ShellMenu(at) => self.shell_menu(at),
            Action::Properties(p) => self.host.properties(&p),
        }
    }

    // ---- Menus ---------------------------------------------------------------------------------

    fn menu(&mut self, at: (f32, f32), fill: impl FnOnce(&App, &mut Menu)) {
        let mut m = Menu::new(at);
        fill(self, &mut m);
        self.hover = None;
        self.overlay = Some(Overlay::Menu(m));
        self.redraw();
    }

    fn scan_menu(&mut self, at: (f32, f32)) {
        self.menu(at, |app, m| {
            for v in app.drives.iter().take(20) {
                let used = format_size(v.total.saturating_sub(v.free), Unit::Auto);
                m.add(drive_name(v), Action::Scan(v.root.clone())).hint(used + " used");
            }
            m.gap();
            m.add("Choose folder…", Action::PickFolder).hint(shortcut("O"));
            m.add("Open a saved scan…", Action::OpenSaved);
        });
    }

    fn more_menu(&mut self, at: (f32, f32)) {
        self.menu(at, |app, m| {
            let e = app.current();
            let done = e.is_some_and(|e| !e.scan.running());
            m.add("Save this scan…", Action::SaveScan).hint(shortcut("S")).enable(done);
            m.add("Compare with a saved scan…", Action::Compare).enable(done);
            m.add("Remove this scan from the list", Action::CloseScan(e.map_or(0, |e| e.id))).enable(e.is_some());
            m.gap();
            m.add("Folders and files to skip…", Action::EditExcludes).check(!app.settings.excludes.is_empty());
            m.add("Remember sizes for the History view", Action::KeepHistory).check(app.settings.keep_history);
            if cfg!(windows) {
                let on = app.host.explorer_menu_installed();
                m.add("Add “Scan with DiskCanopy” to Explorer", Action::ExplorerMenu(!on)).check(on);
            }
            m.gap();
            m.add("Use the system's theme", Action::SystemTheme).check(app.settings.theme == ThemeChoice::System);
            m.add("About and shortcuts", Action::About).hint("F1");
        });
    }

    fn export_menu(&mut self, at: (f32, f32)) {
        self.menu(at, |app, m| {
            let list = !matches!(app.view, View::Map | View::Chart);
            m.add("Folders below the selected one…", Action::ExportFolders { files: false }).hint(shortcut("E"));
            m.add("Folders and files…", Action::ExportFolders { files: true });
            m.add("The list on the right…", Action::ExportList).enable(list);
            m.add("Copy the list on the right", Action::CopyList).enable(list);
        });
    }

    pub fn item_menu(&mut self, nodes: Vec<u32>, scan: u32, at: (f32, f32)) {
        let Some(e) = self.entry(scan) else { return };
        let (tree, saved) = (e.scan.clone(), e.saved);
        let s = tree.store();
        let Some(first) = nodes.first().copied() else { return };
        let (one, dir, root) = (nodes.len() == 1, s.is_dir(first), nodes.contains(&0));
        let busy = tree.running() || self.removing;
        let at_ref = Ref { scan, node: first };
        let paths: Vec<Vec<u8>> = nodes.iter().map(|n| s.path(*n)).collect();
        let path = paths[0].clone();
        let in_list = dir && !root || !dir && self.folder().is_some_and(|f| f.node != s.parent(first));
        self.menu(at, |_, m| {
            if one && !saved {
                m.add(if dir { format!("Open in {}", sys::FILE_MANAGER) } else { "Open".into() }, Action::Open(path.clone()));
                if !root {
                    m.add(format!("Show in {}", sys::FILE_MANAGER), Action::Reveal(path.clone()));
                }
                if dir {
                    m.add("Open a terminal here", Action::Terminal(path.clone()));
                }
            }
            if one && in_list {
                m.add(if dir { "Look inside" } else { "Show in the tree" }, Action::GoTo(at_ref));
            }
            if one && dir && (root || !saved) {
                m.gap();
                let item = m.add(if root { "Scan again" } else { "Scan this folder again" }, Action::Refresh(at_ref));
                item.enable(!busy).hint(if root { "F5" } else { "" });
            }
            m.gap();
            m.add(if one { "Copy path" } else { "Copy paths" }, Action::Copy(paths)).hint(shortcut("C"));
            if one && !root {
                m.add("Skip this from now on", Action::Skip(path.clone()));
            }
            m.gap();
            if !saved {
                let remove = Action::Remove(Removal { scan, nodes, permanent: false });
                m.add(format!("Move to the {}…", sys::TRASH), remove).hint("Del").enable(!root && !busy);
            }
            if root {
                m.add("Remove this scan from the list", Action::CloseScan(scan));
            }
            if cfg!(windows) && one && !saved {
                m.gap();
                m.add("Windows menu…", Action::ShellMenu(at_ref));
                m.add("Properties", Action::Properties(path)).hint("Alt+Enter");
            }
        });
    }

    fn about(&mut self) {
        let mut d = Dialog::new(format!("DiskCanopy {}", env!("CARGO_PKG_VERSION")));
        d.body.push("Shows what fills your disk.".into());
        let c = shortcut;
        d.pairs = [
            (c("O"), "Scan a folder"),
            ("F5".into(), "Scan again"),
            ("Shift+F5".into(), "Only this folder"),
            ("Esc".into(), "Stop scanning"),
            (c("F"), "Search"),
            (c("1 … 0"), "Switch views"),
            ("Tab".into(), "Tree or list"),
            ("Backspace".into(), "Up one folder"),
            ("Alt+Left".into(), "Back"),
            ("Enter".into(), "Open"),
            ("Del".into(), "Delete"),
            (c("C"), "Copy path"),
            (c("E"), "Export"),
            (c("S"), "Save the scan"),
        ]
        .into();
        d.body.push(String::new());
        d.body.push("Search examples:  *.mp4;*.mkv    size:>1gb older:1y    ext:zip,rar    type:folder node_modules    /^IMG_\\d+/".into());
        d.buttons.push(("Close".into(), None));
        self.overlay = Some(Overlay::Dialog(d));
    }

    // ---- Files ---------------------------------------------------------------------------------

    /// Opens something with another program, without making the window wait for it.
    fn outside(&mut self, what: Outside, path: Vec<u8>) {
        let (run, post) = (self.host.outside(), self.post.clone());
        let work = move || {
            if let Err(e) = run(what, &path) {
                post.call(move |a| a.error(format!("Could not open {}. {e}", show(&path))));
            }
        };
        let _ = std::thread::Builder::new().spawn(work);
    }

    /// Enter or a double click on a file or folder.
    pub fn open_item(&mut self, at: Ref) {
        if self.is_picture(at.scan) {
            return;
        }
        if let Some(p) = self.path_of(at) {
            self.act(Action::Open(p));
        }
    }

    pub fn copy(&mut self, text: String, done: &str) {
        let r = self.host.copy(text);
        self.report(r, done);
    }

    fn ask(&mut self, ask: AskPath, then: impl FnOnce(&mut App, PathBuf) + Send + 'static) {
        self.host.ask_path(ask, self.post.clone(), Box::new(then));
    }

    fn shell_menu(&mut self, at: Ref) {
        let Some(path) = self.path_of(at) else { return };
        if let Err(e) = self.host.shell_menu(&path) {
            self.error(e);
        }
        // The chosen command may have deleted or renamed it.
        if at.node != 0 && !sys::exists(&path) {
            self.forget(at.scan, &[at.node]);
        }
    }

    pub fn remove_picked(&mut self, permanent: bool) {
        if let Some(scan) = self.sel.map(|s| s.scan) {
            self.ask_remove(Removal { scan, nodes: self.picked_nodes(), permanent });
        }
    }

    /// Checks everything that is about to be deleted and gives the paths, or says why not.
    fn check_removal(&mut self, r: &mut Removal) -> Result<Vec<Vec<u8>>, String> {
        let Some(e) = self.entry(r.scan) else { return Ok(Vec::new()) };
        let (scan, saved) = (e.scan.clone(), e.saved);
        if saved {
            return Err("This is a saved scan. Scan the folder again to delete files.".into());
        }
        if scan.running() || self.removing {
            return Err("Wait until the current work is finished before deleting.".into());
        }
        let s = scan.store();
        // Items inside another chosen folder go with it.
        let all: HashSet<u32> = r.nodes.iter().copied().collect();
        r.nodes.retain(|n| !s.removed(*n) && !s.up(s.parent(*n)).any(|p| all.contains(&p) || s.removed(p)));
        r.nodes.dedup();
        let protected = sys::protected();
        let mut paths = Vec::new();
        for n in &r.nodes {
            let path = s.path(*n);
            let name = show(&path).into_owned();
            // Links in the path could lead somewhere else than it seems.
            let Some(real) = sys::real_path(&path).filter(|_| *n != 0) else {
                return Err(format!("{name} cannot be found any more. Scan again."));
            };
            if sys::is_ambiguous(&path) {
                return Err(format!("{name} has an unusual name that could be mistaken for another file, so it cannot be deleted here."));
            }
            if protected.has(&path) || protected.has(&real) {
                return Err(format!("{name} belongs to the system or your account and cannot be deleted here."));
            }
            paths.push(path);
        }
        Ok(paths)
    }

    /// “name” or “12 items”.
    fn describe(&self, r: &Removal) -> String {
        match (&r.nodes[..], self.entry(r.scan)) {
            ([one], Some(e)) => format!("“{}”", e.scan.store().show_name(*one)),
            _ => format!("{} items", format_count(r.nodes.len() as u64)),
        }
    }

    fn ask_remove(&mut self, mut r: Removal) {
        let paths = match self.check_removal(&mut r) {
            Ok(p) if p.is_empty() => return,
            Ok(p) => p,
            Err(e) => return self.error(e),
        };
        let what = self.describe(&r);
        let bytes: u64 = self.scan_of(r.scan).map_or(0, |scan| r.nodes.iter().map(|n| scan.store().alloc(*n)).sum());
        let mut d =
            Dialog::new(if r.permanent { format!("Delete {what} for good?") } else { format!("Move {what} to the {}?", sys::TRASH) });
        d.body.push(format!("{} on disk", self.size_text(bytes)));
        d.body.extend(paths.iter().take(5).map(|p| show(p).into_owned()));
        if paths.len() > 5 {
            d.body.push(format!("and {} more", format_count(paths.len() as u64 - 5)));
        }
        if self.view == View::Dupes {
            let chosen: HashSet<u32> = r.nodes.iter().copied().collect();
            let groups = self.lines.split(|l| l.header).filter(|g| !g.is_empty());
            let lost = groups.filter(|g| g.iter().all(|l| chosen.contains(&l.node))).count();
            if lost > 0 {
                let files = if lost == 1 { "file" } else { "files" };
                d.body.push(String::new());
                d.body.push(format!("Careful: for {} {files} you ticked every copy, so none will be left.", format_count(lost as u64)));
            }
        }
        d.body.push(String::new());
        d.body.push(if r.permanent {
            "This cannot be undone.".into()
        } else {
            format!("The space becomes free once you empty the {}.", sys::TRASH)
        });
        d.danger = r.permanent;
        d.focus = usize::from(r.permanent);
        let yes = if r.permanent { "Delete for good".into() } else { format!("Move to {}", sys::TRASH) };
        d.buttons = vec![(yes, Some(Action::RemoveNow(r))), ("Cancel".into(), None)];
        self.overlay = Some(Overlay::Dialog(d));
        self.redraw();
    }

    fn remove_now(&mut self, mut r: Removal) {
        // Time has passed since the question, so everything is checked again.
        let asked = r.nodes.len();
        let paths = match self.check_removal(&mut r) {
            Ok(p) if p.len() == asked => p,
            Ok(_) => return self.error("Something changed in the meantime. Please try again."),
            Err(e) => return self.error(e),
        };
        let what = self.describe(&r);
        let (remove, post) = (self.host.remover(), self.post.clone());
        self.removing = true;
        self.toast(format!("Deleting {what}…"));
        // Not a job: it must never be cancelled half-way or lose its result.
        let work = move || {
            let result = remove(&paths, r.permanent);
            let gone: Vec<u32> = r.nodes.iter().zip(&paths).filter(|(_, p)| !sys::exists(p)).map(|(n, _)| *n).collect();
            post.call(move |a| {
                a.removing = false;
                a.forget(r.scan, &gone);
                a.refresh_drives();
                let left = r.nodes.len() - gone.len();
                if left == 0 {
                    a.toast(if r.permanent { format!("Deleted {what}") } else { format!("Moved to the {}: {what}", sys::TRASH) });
                } else {
                    let why = result.err().unwrap_or_else(|| "They may be in use.".into());
                    a.error(format!("{} of {} could not be deleted. {why}", format_count(left as u64), format_count(r.nodes.len() as u64)));
                }
            });
        };
        if std::thread::Builder::new().spawn(work).is_err() {
            self.removing = false;
            self.error("The computer has no room for another task right now.");
        }
    }

    /// Takes deleted items out of the tree.
    fn forget(&mut self, id: u32, gone: &[u32]) {
        let Some(scan) = self.scan_of(id) else { return };
        let s = scan.store();
        gone.iter().for_each(|n| s.remove(*n));
        self.back.retain(|r| r.scan != id || !s.up(r.node).any(|p| s.removed(p)));
        self.map.pick = None;
        if let Some(sel) = self.sel.filter(|r| r.scan == id) {
            // Climbs out of a deleted folder.
            let top = s.up(sel.node).filter(|p| s.removed(*p)).last();
            if let Some(top) = top {
                self.rebuild_tree();
                self.select_with(Ref { scan: id, node: s.parent(top) }, true, false);
            }
        }
        self.rebuild_tree();
        self.refresh_view(true);
        self.redraw();
    }

    // ---- Saving, comparing, exporting ----------------------------------------------------------

    fn save_scan(&mut self) {
        let Some(scan) = self.current_scan().filter(|s| !s.running()) else { return };
        let name = format!("{} {}.dcscan", safe_name(&scan.show_root()), format_date(scan.finished_at(), false));
        self.ask(AskPath { kind: AskKind::Save, title: "Save this scan", types: SCAN_FILE, name }, move |a, file| {
            a.toast("Saving…");
            a.launch(Job::File, move |_| {
                let r = snapshot::save(&scan, &file);
                Some(move |a: &mut App| a.report(r, "Scan saved. Compare it with a later scan to see what grew."))
            });
        });
    }

    fn compare_with(&mut self) {
        let Some((id, scan)) = self.current().filter(|e| !e.scan.running()).map(|e| (e.id, e.scan.clone())) else { return };
        let ask = AskPath { kind: AskKind::Open, title: "Compare with a saved scan", types: SCAN_FILE, name: String::new() };
        self.ask(ask, move |a, file| {
            a.toast("Comparing…");
            a.launch(Job::File, move |_| {
                let old = snapshot::load(&file).and_then(|old| {
                    let same = scan.store().same_name(old.root(), scan.root());
                    if same { Ok(old) } else { Err(format!("That scan is of {}, not of {}.", old.show_root(), scan.show_root())) }
                });
                Some(move |a: &mut App| match old {
                    Ok(old) => a.set_comparison(id, old),
                    Err(e) => a.error(e),
                })
            });
        });
    }

    pub fn set_comparison(&mut self, id: u32, old: Arc<crate::core::scan::Scan>) {
        let Some(now) = self.scan_of(id) else { return };
        self.toast = None;
        self.compare = Some((id, Comparison::new(now, old)));
        self.tree_sort = (Col::Change, true);
        self.rebuild_tree();
        self.rebuild_lines();
        self.redraw();
    }

    pub fn export_folders(&mut self, files: bool) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return };
        if scan.running() {
            return self.error("Wait for the scan to finish before exporting.");
        }
        let unit = self.unit();
        let name = safe_name(&scan.store().show_name(dir.node)) + " report.csv";
        self.ask(AskPath { kind: AskKind::Save, title: "Export", types: REPORTS, name }, move |a, file| {
            a.toast("Exporting…");
            a.launch(Job::File, move |_| {
                let format = report::Format::for_file(&file);
                // A web page with a million rows helps nobody.
                let max_depth = (format == report::Format::Html).then_some(if files { 3 } else { 4 });
                let r = report::export_tree(&scan, dir.node, &report::Options { format, max_depth, files, unit }, &file);
                Some(move |a: &mut App| a.report(r, &format!("Exported to {}", file.display())))
            });
        });
    }

    fn export_list(&mut self) {
        let table = self.table();
        let ask = AskPath { kind: AskKind::Save, title: "Export this list", types: REPORTS, name: "DiskCanopy list.csv".into() };
        self.ask(ask, move |a, file| {
            let r = report::export_table(&table, &file);
            a.report(r, &format!("Exported to {}", file.display()));
        });
    }
}
