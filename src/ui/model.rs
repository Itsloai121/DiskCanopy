//! What the window shows: the rows of the tree, the rows of the lists, and the background jobs that
//! fill them.
use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::analysis::{Metric, analyze, owners};
use crate::core::compare::Comparison;
use crate::core::report::Table;
use crate::core::scan::{Options, Scan, State};
use crate::core::search::{Query, search};
use crate::core::store::{NONE, Store};
use crate::core::text::*;
use crate::core::{dupes, history, snapshot, treemap};
use crate::sys;

use super::app::*;

/// Search results kept, largest first; beyond this nobody scrolls.
const MAX_RESULTS: usize = 50_000;

/// Sorts signed changes in the right order as unsigned numbers.
fn signed_key(v: i64) -> u64 {
    v as u64 ^ 1 << 63
}

pub fn ratio(a: u64, b: u64) -> f64 {
    if b == 0 { 0.0 } else { (a as f64 / b as f64).clamp(0.0, 1.0) }
}

fn directed(o: Ordering, down: bool) -> Ordering {
    if down { o.reverse() } else { o }
}

/// The first `max` in this order, sorted, and how many were left out.
fn best<T>(v: &mut Vec<T>, max: usize, mut order: impl FnMut(&T, &T) -> Ordering) -> usize {
    let hidden = v.len().saturating_sub(max);
    if hidden > 0 {
        v.select_nth_unstable_by(max, &mut order);
        v.truncate(max);
    }
    v.sort_by(order);
    hidden
}

pub struct Column {
    pub col: Col,
    pub title: &'static str,
    /// 0 takes the remaining space.
    pub width: f32,
    pub right: bool,
}

#[derive(Default)]
pub struct Cell {
    pub text: String,
    /// Draws a bar behind the text.
    pub share: Option<f64>,
    /// More than 0 = grew, less = shrank.
    pub change: i8,
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Cell { text, ..Default::default() }
    }
}

impl App {
    // ---- Tree ----------------------------------------------------------------------------------

    pub fn rebuild_tree(&mut self) {
        let mut rows = Vec::with_capacity(self.rows.len());
        let scans: Vec<_> = self.scans.iter().map(|e| (e.id, e.scan.clone())).collect();
        for (id, scan) in scans {
            self.add_rows(id, scan.store(), &mut rows);
        }
        self.rows = rows;
        self.tree_scroll.set_content(self.rows.len() as f32 * ROW_H);
    }

    fn tree_key(&mut self, scan: u32, s: &Store, i: u32) -> u64 {
        match self.tree_sort.0 {
            Col::Alloc => s.alloc(i),
            Col::Percent => self.settings.metric.of(s, i),
            Col::Files => Metric::Files.of(s, i),
            Col::Dirs => u64::from(s.dirs(i)),
            Col::Modified => u64::from(s.mtime(i)),
            Col::Change => match &mut self.compare {
                Some((id, c)) if *id == scan => signed_key(c.delta(i, self.settings.metric)),
                _ => s.size(i),
            },
            _ => s.size(i),
        }
    }

    /// Works with a list instead of calling itself, because folders can be nested very deeply.
    fn add_rows(&mut self, scan: u32, s: &Store, rows: &mut Vec<TreeRow>) {
        enum Todo {
            Item(u32, u32),
            Group(TreeRow, Vec<u32>),
        }
        let (by, down) = self.tree_sort;
        let order = |a: &(u64, u32), b: &(u64, u32)| {
            let names = || compare_names(s.name(a.1), s.name(b.1));
            if by == Col::Name { directed(names(), down) } else { directed(a.0.cmp(&b.0), down).then_with(names) }
        };
        let row = |node, depth, dir: bool| TreeRow {
            at: Ref { scan, node },
            depth,
            group: false,
            open: false,
            can_open: dir && !s.child_range(node).is_empty(),
            size: s.size(node),
            alloc: s.alloc(node),
            files: if dir { s.files(node) } else { 1 },
            hidden: 0,
        };
        let add_files = |app: &mut App, files: Vec<u32>, dir: u32, depth: u32, rows: &mut Vec<TreeRow>| {
            let mut keyed: Vec<_> = files.iter().map(|i| (app.tree_key(scan, s, *i), *i)).collect();
            let hidden = best(&mut keyed, MAX_ROWS, order) as u32;
            rows.extend(keyed.iter().map(|(_, i)| row(*i, depth, false)));
            if hidden > 0 {
                rows.push(TreeRow { group: true, can_open: false, files: hidden, hidden, ..row(dir, depth, false) });
            }
        };
        let mut todo = vec![Todo::Item(0, 0)];
        while let Some(next) = todo.pop() {
            let (dir, depth) = match next {
                Todo::Group(r, files) => {
                    rows.push(r);
                    if r.open {
                        add_files(self, files, r.at.node, r.depth + 1, rows);
                    }
                    continue;
                }
                Todo::Item(node, depth) => (node, depth),
            };
            let mut this = row(dir, depth, s.is_dir(dir));
            this.open = this.can_open && self.open.contains(&(this.at, false));
            rows.push(this);
            if !this.open {
                continue;
            }
            let (folders, files): (Vec<u32>, Vec<u32>) = s.children(dir).partition(|i| s.is_dir(*i));
            if folders.is_empty() {
                add_files(self, files, dir, depth + 1, rows);
                continue;
            }
            let mut folders: Vec<_> = folders.into_iter().map(|i| (self.tree_key(scan, s, i), i)).collect();
            folders.sort_unstable_by(order);
            let mut below: Vec<Todo> = folders.iter().map(|(_, i)| Todo::Item(*i, depth + 1)).collect();
            if !files.is_empty() {
                let sum = |f: fn(&Store, u32) -> u64| files.iter().map(|i| f(s, *i)).sum::<u64>();
                let group = TreeRow {
                    group: true,
                    can_open: true,
                    open: self.open.contains(&(this.at, true)),
                    size: sum(Store::size),
                    alloc: sum(Store::alloc),
                    files: files.len() as u32,
                    ..row(dir, depth + 1, false)
                };
                let by = if by == Col::Percent { metric_col(self.settings.metric) } else { by };
                let key = match by {
                    Col::Size => Some(group.size),
                    Col::Alloc => Some(group.alloc),
                    Col::Files => Some(u64::from(group.files)),
                    Col::Modified => files.iter().map(|i| u64::from(s.mtime(*i))).max(),
                    _ => None, // the end of the list
                };
                let after = |f: &(u64, u32)| key.is_none_or(|k| directed(f.0.cmp(&k), down) != Ordering::Greater);
                below.insert(folders.partition_point(after), Todo::Group(group, files));
            }
            todo.extend(below.into_iter().rev());
        }
    }

    pub fn row_of(&self, at: Ref) -> Option<usize> {
        self.rows.iter().position(|r| !r.group && r.at == at)
    }

    /// `want`: open, close, or the opposite of now.
    pub fn toggle(&mut self, row: usize, want: Option<bool>) {
        let Some(r) = self.rows.get(row).copied().filter(|r| r.can_open) else { return };
        let open = want.unwrap_or(!r.open);
        if open == r.open {
            return;
        }
        if open {
            self.open.insert((r.at, r.group));
        } else {
            self.open.remove(&(r.at, r.group));
        }
        self.rebuild_tree();
        self.redraw();
    }

    /// Selects an item and opens every folder above it.
    pub fn go_to(&mut self, at: Ref) {
        self.select_with(at, true, true);
    }
    /// Selects an item that is already visible in the tree.
    pub fn select(&mut self, at: Ref) {
        self.select_with(at, false, true);
    }

    pub fn select_with(&mut self, at: Ref, reveal: bool, remember: bool) {
        let Some(scan) = self.scan_of(at.scan) else { return };
        let s = scan.store();
        let old = self.sel;
        let old_folder = self.folder();
        if reveal {
            let mut changed = false;
            for p in s.up(s.parent(at.node)) {
                let p = Ref { node: p, ..at };
                changed |= self.open.insert((p, false));
                if p.node == s.parent(at.node) && !s.is_dir(at.node) && s.dirs(p.node) > 0 {
                    changed |= self.open.insert((p, true));
                }
            }
            if changed || self.row_of(at).is_none() {
                self.rebuild_tree();
            }
        }
        self.sel = Some(at);
        if let Some(old) = old.filter(|o| remember && *o != at) {
            self.back.push(old);
            if self.back.len() > 100 {
                self.back.remove(0);
            }
        }
        if let Some(row) = self.row_of(at) {
            self.tree_scroll.show(row as f32 * ROW_H, ROW_H);
        }
        if old_folder != self.folder() {
            self.table_scroll.jump(0.0);
            self.clear_picked();
            self.refresh_view(true);
        }
        self.map.pick = (!s.is_dir(at.node)).then_some(at.node);
        self.redraw();
    }

    pub fn clear_picked(&mut self) {
        self.picked.clear();
        self.focus_line = None;
        self.anchor_line = None;
    }

    pub fn expand_to(&mut self, levels: u32) {
        self.open.clear();
        for e in &self.scans {
            let s = e.scan.store();
            let mut queue = VecDeque::from([(0, 0)]);
            // Limits what opens at once: nobody reads a tree with a million rows.
            let mut left = 60_000;
            while let Some((node, depth)) = queue.pop_front() {
                if depth < levels && left > 0 {
                    left -= 1;
                    self.open.insert((Ref { scan: e.id, node }, false));
                    queue.extend(s.children(node).filter(|c| s.is_dir(*c)).map(|c| (c, depth + 1)));
                }
            }
        }
        self.rebuild_tree();
        if let Some(row) = self.sel.and_then(|s| self.row_of(s)) {
            self.tree_scroll.show(row as f32 * ROW_H, ROW_H);
        }
        self.redraw();
    }

    // ---- Lists ---------------------------------------------------------------------------------

    pub fn set_view(&mut self, v: View) {
        if self.view == v {
            return;
        }
        self.view = v;
        self.clear_picked();
        self.table_scroll.jump(0.0);
        self.refresh_view(false);
        self.redraw();
    }

    /// `force` when the numbers may have changed.
    pub fn refresh_view(&mut self, force: bool) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else {
            self.lines.clear();
            return;
        };
        if force {
            self.map.stale = true;
            self.version += 1;
        }
        let needs = matches!(self.view, View::Types | View::Ages | View::Top | View::Map);
        if needs && (force || self.breakdown_of != Some(dir)) {
            self.breakdown_busy = true;
            let scan = scan.clone();
            self.launch(Job::Breakdown, move |cancel| {
                let b = analyze(scan.store(), dir.node, 500, cancel)?;
                Some(move |a: &mut App| {
                    a.breakdown = b;
                    a.breakdown_of = Some(dir);
                    a.breakdown_busy = false;
                    a.rebuild_lines();
                    a.redraw();
                })
            });
        }
        if self.view == View::History {
            self.history = history::read(&self.history_file(), &scan.show_root());
        }
        self.rebuild_lines();
    }

    fn history_file(&self) -> std::path::PathBuf {
        self.data_dir.join("history.tsv")
    }

    pub fn columns(&self) -> Vec<Column> {
        let c = |col, title, width, right| Column { col, title, width, right };
        let (name, size) = (c(Col::Name, "Name", 0.0, false), c(Col::Size, "Size", 84.0, true));
        let alloc = c(Col::Alloc, "On disk", 84.0, true);
        let changed = c(Col::Modified, "Modified", 122.0, true);
        let share = c(Col::Share, "Share", 170.0, true);
        match self.view {
            View::Details => {
                let mut v = vec![name, size];
                if self.comparing() {
                    v.push(c(Col::Change, "Change", 92.0, true));
                }
                v.extend([alloc, c(Col::Percent, "% of folder", 140.0, true), c(Col::Files, "Files", 72.0, true), changed]);
                v
            }
            View::Types => {
                vec![
                    c(Col::Type, "Type", 0.0, false),
                    c(Col::Kind, "Kind", 110.0, false),
                    size,
                    alloc,
                    share,
                    c(Col::Files, "Files", 80.0, true),
                ]
            }
            View::Top | View::Search | View::Dupes => vec![name, size, changed, c(Col::Folder, "Folder", 0.0, false)],
            View::Owners => vec![c(Col::Owner, "Owner", 0.0, false), size, alloc, share, c(Col::Files, "Files", 90.0, true)],
            View::History => vec![
                c(Col::Scanned, "Scanned", 0.0, false),
                Column { width: 100.0, ..size },
                c(Col::Change, "Change", 100.0, true),
                Column { width: 100.0, ..alloc },
                c(Col::Files, "Files", 100.0, true),
            ],
            View::Map | View::Chart | View::Ages => Vec::new(),
        }
    }

    /// The scan on the screen is being compared with an older one.
    pub fn comparing(&self) -> bool {
        self.compare.as_ref().is_some_and(|(id, _)| self.sel.is_some_and(|s| s.scan == *id))
    }

    pub fn rebuild_lines(&mut self) {
        // Keep what is highlighted when a running scan adds rows.
        let node_at = |i: usize| self.lines.get(i).map(|l| l.node).filter(|n| *n != NONE);
        let keep: BTreeSet<u32> = self.picked.iter().filter_map(|i| node_at(*i)).collect();
        let focus = self.focus_line.and_then(node_at);
        self.lines.clear();
        if let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) {
            let s = scan.store();
            let nodes = |v: &[u32]| v.iter().filter(|i| !s.removed(**i)).map(|i| Line::node(*i)).collect();
            self.lines = match self.view {
                View::Details => s.children(dir.node).map(Line::node).collect(),
                View::Types if self.breakdown_of.is_some_and(|b| b.scan == dir.scan) => {
                    (0..self.breakdown.types.len()).map(Line::index).collect()
                }
                View::Top if self.breakdown_of.is_some_and(|b| b.scan == dir.scan) => nodes(&self.breakdown.top),
                View::Search if self.results_of.is_some_and(|r| r.scan == dir.scan) => nodes(&self.results),
                View::Owners => (0..self.owners.len()).map(Line::index).collect(),
                View::History => (0..self.history.len()).rev().map(Line::index).collect(),
                View::Dupes if self.dupes_of.is_some_and(|d| d.scan == dir.scan) => {
                    let mut lines = Vec::new();
                    for (index, g) in self.dupes.iter().enumerate() {
                        let files: Vec<Line> = nodes(&g.files);
                        if files.len() > 1 {
                            lines.push(Line { header: true, ..Line::index(index) });
                            lines.extend(files);
                        }
                    }
                    lines
                }
                _ => Vec::new(),
            };
            self.sort_lines(s);
        }
        self.picked.clear();
        self.focus_line = None;
        for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.node != NONE) {
            if keep.contains(&l.node) {
                self.picked.insert(i);
            }
            if focus == Some(l.node) {
                self.focus_line = Some(i);
            }
        }
        self.anchor_line = self.focus_line;
        self.table_scroll.set_content(self.lines.len() as f32 * ROW_H);
    }

    fn sort_lines(&mut self, s: &Store) {
        let (by, down) = self.sort[&self.view];
        if matches!(self.view, View::Dupes | View::History) || !self.columns().iter().any(|c| c.col == by) {
            return;
        }
        let mut lines = std::mem::take(&mut self.lines);
        let hidden = match by {
            Col::Name => {
                best(&mut lines, MAX_ROWS, |a, b| directed(compare_names(s.name(a.node), s.name(b.node)), down).then(a.node.cmp(&b.node)))
            }
            Col::Folder | Col::Type | Col::Owner | Col::Kind => {
                let text = |l: &Line| match by {
                    Col::Folder => lower(&s.show_path(s.parent(l.node))),
                    Col::Type => self.breakdown.types[l.index].ext.clone(),
                    Col::Kind => self.breakdown.types[l.index].category.name().into(),
                    _ => lower(&self.owners[l.index].name),
                };
                let mut keyed: Vec<_> = lines.iter().map(|l| (text(l), *l)).collect();
                let hidden = best(&mut keyed, MAX_ROWS, |a, b| {
                    directed(a.0.cmp(&b.0), down).then((a.1.node, a.1.index).cmp(&(b.1.node, b.1.index)))
                });
                lines = keyed.into_iter().map(|k| k.1).collect();
                hidden
            }
            _ => {
                let mut keyed: Vec<_> = lines.iter().map(|l| (self.line_number(s, l, by), *l)).collect();
                let hidden = best(&mut keyed, MAX_ROWS, |a, b| {
                    directed(a.0.cmp(&b.0), down).then((a.1.node, a.1.index).cmp(&(b.1.node, b.1.index)))
                });
                lines = keyed.into_iter().map(|k| k.1).collect();
                hidden
            }
        };
        if hidden > 0 {
            lines.push(Line { header: true, hidden: hidden as u32, ..Line::index(0) });
        }
        self.lines = lines;
    }

    fn line_number(&mut self, s: &Store, l: &Line, by: Col) -> u64 {
        let metric = self.settings.metric;
        let sum = match self.view {
            View::Types => Some(self.breakdown.types[l.index].sum),
            View::Owners => Some(self.owners[l.index].sum),
            _ => None,
        };
        if let Some(sum) = sum {
            return match by {
                Col::Alloc => sum.alloc,
                Col::Files => sum.files,
                Col::Share => sum.get(metric),
                _ => sum.size,
            };
        }
        match by {
            Col::Alloc => s.alloc(l.node),
            Col::Files => Metric::Files.of(s, l.node),
            Col::Percent => metric.of(s, l.node),
            Col::Modified => u64::from(s.mtime(l.node)),
            Col::Change => self.compare.as_mut().map_or(0, |(_, c)| signed_key(c.delta(l.node, metric))),
            _ => s.size(l.node),
        }
    }

    /// The change since the older scan, for the tree and the lists.
    pub fn change_cell(&mut self, node: u32) -> Cell {
        let (metric, unit) = (self.settings.metric, self.unit());
        let Some((_, c)) = &mut self.compare else { return Cell::default() };
        if c.old(node).is_none() {
            return Cell { text: "new".into(), change: 1, share: None };
        }
        let d = c.delta(node, metric);
        let text = match d {
            0 => "–".into(),
            _ if metric != Metric::Files => format_delta(d, unit),
            _ => format!("{}{}", if d > 0 { "+" } else { "−" }, format_count(d.unsigned_abs())),
        };
        Cell { text, change: d.signum() as i8, share: None }
    }

    pub fn cell(&mut self, s: &Store, l: &Line, col: Col) -> Cell {
        let metric = self.settings.metric;
        let share = |part: u64, all: u64| {
            let f = ratio(part, all);
            Cell { text: format_percent(f), share: Some(f), change: 0 }
        };
        if matches!(self.view, View::Types | View::Owners) && !l.header {
            let (sum, all) = if self.view == View::Types {
                (self.breakdown.types[l.index].sum, self.breakdown.all.get(metric))
            } else {
                (self.owners[l.index].sum, self.owners.iter().map(|o| o.sum.get(metric)).sum())
            };
            return match col {
                Col::Type => match self.breakdown.types[l.index].ext.as_str() {
                    "" => "(no extension)".to_owned().into(),
                    ext => format!(".{ext}").into(),
                },
                Col::Kind => self.breakdown.types[l.index].category.name().to_owned().into(),
                Col::Owner => self.owners[l.index].name.clone().into(),
                Col::Size => self.size_text(sum.size).into(),
                Col::Alloc => self.size_text(sum.alloc).into(),
                Col::Files => format_count(sum.files).into(),
                Col::Share => share(sum.get(metric), all),
                _ => Cell::default(),
            };
        }
        if self.view == View::History {
            let p = self.history[l.index];
            return match col {
                Col::Scanned => format_date(p.when, true).into(),
                Col::Size => self.size_text(p.size).into(),
                Col::Alloc => self.size_text(p.alloc).into(),
                Col::Files => format_count(p.files).into(),
                Col::Change if l.index > 0 => {
                    let d = p.size as i64 - self.history[l.index - 1].size as i64;
                    Cell { text: format_delta(d, self.unit()), change: d.signum() as i8, share: None }
                }
                _ => Cell::default(),
            };
        }
        if l.header {
            if !matches!(col, Col::Name | Col::Type | Col::Owner) {
                return Cell::default();
            }
            if l.hidden > 0 {
                return format!("{} more not listed. Sort by another column or search to reach them.", format_count(u64::from(l.hidden)))
                    .into();
            }
            let g = &self.dupes[l.index];
            let left = g.files.iter().filter(|i| !s.removed(**i)).count() as u64;
            let (each, free) = (self.size_text(g.size), self.size_text(g.size * left.saturating_sub(1)));
            return format!("{} copies of {each}  •  {free} could be freed", format_count(left)).into();
        }
        let n = l.node;
        match col {
            Col::Name => s.show_name(n).into_owned().into(),
            Col::Size => self.size_text(s.size(n)).into(),
            Col::Alloc => self.size_text(s.alloc(n)).into(),
            Col::Files if s.is_dir(n) => format_count(u64::from(s.files(n))).into(),
            Col::Modified => format_date(s.mtime(n), true).into(),
            Col::Folder => s.show_path(s.parent(n)).into(),
            Col::Percent => share(metric.of(s, n), if s.parent(n) == NONE { 0 } else { metric.of(s, s.parent(n)) }),
            Col::Change if self.comparing() => self.change_cell(n),
            _ => Cell::default(),
        }
    }

    /// The list on the right, to export or copy it.
    pub fn table(&mut self) -> Table {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return Table::default() };
        let s = scan.store();
        let title = format!("{} – {}", self.view.title(), s.show_path(dir.node));
        if self.view == View::Ages {
            let header = ["Last changed", "Size", "On disk", "Files"].map(str::to_owned).to_vec();
            let row = |(label, t): &(&str, crate::core::analysis::Sum)| {
                vec![(*label).to_owned(), self.size_text(t.size), self.size_text(t.alloc), format_count(t.files)]
            };
            return Table { title, header, rows: self.breakdown.ages.iter().map(row).collect() };
        }
        let columns = self.columns();
        let header = columns.iter().map(|c| c.title.to_owned()).collect();
        let lines = self.lines.clone();
        let rows = lines.iter().map(|l| columns.iter().map(|c| self.cell(s, l, c.col).text).collect()).collect();
        Table { title, header, rows }
    }

    pub fn picked_nodes(&self) -> Vec<u32> {
        self.picked.iter().filter_map(|i| self.lines.get(*i)).map(|l| l.node).filter(|n| *n != NONE).collect()
    }

    pub fn rebuild_chart(&mut self) {
        let (Some(scan), Some(at)) = (self.current_scan(), self.folder()) else { return };
        let metric = self.settings.metric;
        let of = Some((at, metric, self.version));
        if self.chart.of == of {
            return;
        }
        let s = scan.store();
        let mut c = Chart { of, ..Chart::default() };
        let folders = s.dirs(at.node) > 0;
        let (mut loose, mut loose_count) = (0, 0);
        let mut parts = Vec::new();
        for i in s.children(at.node) {
            let v = metric.of(s, i);
            c.total += v;
            if folders && !s.is_dir(i) {
                loose += v;
                loose_count += 1;
            } else if v > 0 {
                parts.push((Reverse(v), i));
            }
        }
        const KEEP: usize = 100;
        if parts.len() > KEEP {
            parts.select_nth_unstable(KEEP);
            c.rest = parts[KEEP..].iter().map(|p| p.0.0).sum();
            c.rest_count = parts.len() - KEEP;
            parts.truncate(KEEP);
        }
        c.parts = parts.iter().map(|(v, i)| ChartPart { node: *i, name: s.show_name(*i).into_owned(), value: v.0 }).collect();
        if loose > 0 {
            let name = format!("{} file{} here", format_count(loose_count), if loose_count == 1 { "" } else { "s" });
            c.parts.push(ChartPart { node: NONE, name, value: loose });
        }
        c.parts.sort_by_key(|p| Reverse(p.value));
        self.chart = c;
    }

    // ---- Jobs ----------------------------------------------------------------------------------

    pub fn run_search(&mut self) {
        self.search_due = None;
        self.searched = self.search.text.clone();
        self.search_error.clear();
        let query = Query::parse(&self.searched);
        let (Some(scan), Some(dir), false) = (self.current_scan(), self.folder(), self.searched.trim().is_empty()) else {
            self.cancel_job(Job::Search);
            self.search_busy = false;
            self.searched.clear();
            self.results.clear();
            self.rebuild_lines();
            self.redraw();
            return;
        };
        self.set_view(View::Search);
        self.redraw();
        let q = match query {
            Ok(q) => q,
            Err(e) => {
                self.cancel_job(Job::Search);
                self.search_busy = false;
                self.search_error = e;
                self.results.clear();
                self.rebuild_lines();
                return;
            }
        };
        self.search_busy = true;
        self.launch(Job::Search, move |cancel| {
            let s = scan.store();
            let mut found = search(s, dir.node, &q, cancel)?;
            if found.len() > MAX_RESULTS {
                found.select_nth_unstable_by_key(MAX_RESULTS, |i| Reverse(s.size(*i)));
                found.truncate(MAX_RESULTS);
            }
            Some(move |a: &mut App| {
                a.results = found;
                a.results_of = Some(dir);
                a.search_busy = false;
                a.rebuild_lines();
                a.redraw();
            })
        });
    }

    pub fn start_owners(&mut self) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return };
        if self.is_picture(dir.scan) {
            return;
        }
        self.owners_busy = true;
        self.owners.clear();
        self.owners_done = Arc::default();
        self.owners_of = Some(dir);
        self.rebuild_lines();
        let done = self.owners_done.clone();
        self.launch(Job::Owners, move |cancel| {
            let found = owners(scan.store(), dir.node, &done, cancel)?;
            Some(move |a: &mut App| {
                a.owners = found;
                a.owners_busy = false;
                a.rebuild_lines();
                a.redraw();
            })
        });
        self.start_live();
        self.redraw();
    }

    pub fn start_duplicates(&mut self) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return };
        if self.is_picture(dir.scan) {
            return;
        }
        self.dupes_busy = true;
        self.dupes.clear();
        self.dupes_progress = Arc::default();
        self.dupes_of = Some(dir);
        self.clear_picked();
        self.rebuild_lines();
        let (min, progress) = (self.settings.dup_min, self.dupes_progress.clone());
        self.launch(Job::Dupes, move |cancel| {
            let found = dupes::find(scan.store(), dir.node, min, &progress, cancel)?;
            Some(move |a: &mut App| {
                a.dupes = found;
                a.dupes_busy = false;
                a.rebuild_lines();
                a.redraw();
            })
        });
        self.start_live();
        self.redraw();
    }

    /// Ticks every copy but one of each group. `newest`: which one stays; None ticks nothing.
    pub fn pick_duplicates(&mut self, newest: Option<bool>) {
        self.clear_picked();
        self.redraw();
        let (Some(scan), Some(newest)) = (self.dupes_of.and_then(|d| self.scan_of(d.scan)), newest) else { return };
        let s = scan.store();
        let mut from = 0;
        while from < self.lines.len() {
            let len = self.lines[from + 1..].iter().take_while(|l| !l.header).count();
            let group = from + 1..from + 1 + len;
            let time = |i: &usize| s.mtime(self.lines[*i].node);
            let keep = if newest { group.clone().rev().max_by_key(time) } else { group.clone().min_by_key(time) };
            self.picked.extend(group.clone().filter(|i| Some(*i) != keep));
            from = group.end;
        }
    }

    /// Asks for a treemap of this size in pixels, unless it is there or on its way.
    pub fn ensure_map(&mut self, width: usize, height: usize, scale: f32) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return };
        if width < 8 || height < 8 {
            return;
        }
        let m = &self.map;
        let same_look = m.metric == self.settings.metric && m.dark == self.theme.dark;
        let ready = m.map.as_ref().is_some_and(|t| t.root == dir.node && m.scan == dir.scan && (t.width, t.height) == (width, height));
        if !m.stale && same_look && (ready || (m.busy && m.want == (width, height))) {
            return;
        }
        let (metric, theme) = (self.settings.metric, self.theme);
        self.map = MapState { stale: false, busy: true, want: (width, height), metric, dark: theme.dark, ..std::mem::take(&mut self.map) };
        let style = treemap::Style {
            background: theme.panel,
            folder: theme.folder,
            folder_alt: theme.folder_alt,
            category: theme.category,
            scale,
            header_height: 18.0,
            header_depth: 3,
        };
        self.launch(Job::Map, move |cancel| {
            let map = treemap::build(scan.store(), dir.node, metric, width, height, &style, cancel)?;
            Some(move |a: &mut App| {
                a.map.map = Some(Arc::new(map));
                a.map.scan = dir.scan;
                a.map.busy = false;
                a.redraw();
            })
        });
    }

    // ---- Scans ---------------------------------------------------------------------------------

    /// A saved scan is only looked at: the app never touches files through it, because the file may
    /// be old or come from someone else.
    pub fn is_picture(&mut self, scan: u32) -> bool {
        let saved = self.entry(scan).is_some_and(|e| e.saved);
        if saved {
            self.error("This is a saved scan. Scan the folder again to work with its files.");
        }
        saved
    }

    fn new_scan(&self, root: &[u8]) -> Arc<Scan> {
        Scan::new(root, Options { threads: 0, excludes: self.settings.excludes.clone() })
    }

    fn run_scan(&mut self, id: u32, scan: &Arc<Scan>, top: u32) {
        let post = self.post.clone();
        scan.start(top, move || post.call(move |a| a.scan_done(id)));
        // Shows the first charts soon.
        self.last_live = Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now);
        self.start_live();
    }

    pub fn add_scan(&mut self, scan: Arc<Scan>, saved: bool) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.scans.push(Entry { id, scan, saved });
        self.open.insert((Ref { scan: id, node: 0 }, false));
        self.rebuild_tree();
        self.tree_focus = true;
        self.select(Ref { scan: id, node: 0 });
        id
    }

    /// `path` as the user gave it.
    pub fn start_scan_at(&mut self, path: &std::ffi::OsStr) {
        match sys::full_path(path) {
            Some(root) => self.start_scan(&root),
            None => self.error(format!("Cannot find {}.", path.display())),
        }
    }

    pub fn start_scan(&mut self, root: &[u8]) {
        let same = |e: &&Entry| !e.saved && e.scan.store().same_name(e.scan.root(), root);
        if let Some(id) = self.scans.iter().find(same).map(|e| e.id) {
            let top = Ref { scan: id, node: 0 };
            self.select(top);
            return self.refresh(top);
        }
        let scan = self.new_scan(root);
        let id = self.add_scan(scan.clone(), false);
        self.run_scan(id, &scan, 0);
    }

    pub fn open_saved(&mut self, file: std::path::PathBuf) {
        self.toast(format!("Opening {}…", file.file_name().unwrap_or_default().display()));
        self.launch(Job::File, move |_| {
            let loaded = snapshot::load(&file);
            Some(move |a: &mut App| match loaded {
                Ok(scan) => {
                    a.toast = None;
                    a.add_scan(scan, true);
                }
                Err(e) => a.error(e),
            })
        });
    }

    fn scan_done(&mut self, id: u32) {
        let Some(e) = self.entry(id) else { return };
        let (scan, saved) = (e.scan.clone(), e.saved);
        if scan.running() {
            return;
        }
        let s = scan.store();
        let (open, selected) = self.reopen.remove(&id).unwrap_or_default();
        self.open.extend(open.iter().filter_map(|p| s.find_path(p)).map(|node| (Ref { scan: id, node }, false)));
        self.rebuild_tree();
        if let Some(mut path) = selected {
            // It may be gone; then the closest folder that is still there.
            let node = loop {
                match (s.find_path(&path), path.iter().rposition(|c| *c == s.sep())) {
                    (Some(n), _) => break n,
                    (None, Some(cut)) if cut >= scan.root().len() => path.truncate(cut),
                    _ => break 0,
                }
            };
            self.sel = None;
            self.select_with(Ref { scan: id, node }, true, false);
        }
        self.renew_comparison(id, &scan);
        if scan.state() == State::Done && self.settings.keep_history && !saved {
            let _ = std::fs::create_dir_all(&self.data_dir);
            if let Err(e) = history::append(&self.history_file(), &scan) {
                self.error(format!("Could not write the history: {e}"));
            }
        }
        if scan.state() == State::Failed {
            self.error(scan.error());
        }
        if self.sel.is_some_and(|r| r.scan == id) {
            self.refresh_view(true);
        }
        self.refresh_drives();
        self.redraw();
    }

    fn renew_comparison(&mut self, id: u32, scan: &Arc<Scan>) {
        if let Some((of, c)) = &self.compare
            && *of == id
        {
            self.compare = Some((id, Comparison::new(scan.clone(), c.before().clone())));
        }
    }

    /// Forgets every result that belongs to the numbers of a scan.
    pub fn drop_results(&mut self) {
        for j in [Job::Breakdown, Job::Map, Job::Search, Job::Owners, Job::Dupes] {
            self.cancel_job(j);
        }
        self.breakdown_busy = false;
        self.search_busy = false;
        self.owners_busy = false;
        self.dupes_busy = false;
        self.back.clear();
        self.results.clear();
        self.results_of = None;
        self.owners.clear();
        self.owners_of = None;
        self.dupes.clear();
        self.dupes_of = None;
        self.breakdown = Default::default();
        self.breakdown_of = None;
        self.map = MapState { stale: true, ..MapState::default() };
        self.lines.clear();
        self.clear_picked();
    }

    /// Scans a whole scan or one folder of it again.
    pub fn refresh(&mut self, mut at: Ref) {
        let Some(e) = self.entry(at.scan) else { return };
        let (scan, saved, id) = (e.scan.clone(), e.saved, e.id);
        let s = scan.store();
        if scan.running() || self.removing {
            return;
        }
        if saved {
            if at.node == 0 && s.sep() == sys::SEP {
                self.start_scan(scan.root());
            } else {
                self.is_picture(id);
            }
            return;
        }
        if !s.is_dir(at.node) {
            at.node = s.parent(at.node);
        }
        // The numbers of the items change, so remember what was open by path.
        let open = self.rows.iter().filter(|r| r.at.scan == id && r.open && !r.group).map(|r| s.path(r.at.node)).collect();
        let selected = self.sel.filter(|r| r.scan == id).map(|r| s.path(r.node));
        if selected.is_some() {
            self.sel = Some(at);
        }
        self.reopen.insert(id, (open, selected));
        self.drop_results();
        if at.node == 0 {
            // A fresh object also gives back the memory of the old one.
            let fresh = self.new_scan(scan.root());
            self.scans.iter_mut().filter(|e| e.id == id).for_each(|e| e.scan = fresh.clone());
            self.open.retain(|(r, _)| r.scan != id);
            self.open.insert((at, false));
            self.renew_comparison(id, &fresh);
            self.run_scan(id, &fresh, 0);
        } else {
            self.run_scan(id, &scan, at.node);
        }
        self.rebuild_tree();
        self.redraw();
    }

    pub fn close_scan(&mut self, id: u32) {
        let Some(at) = self.scans.iter().position(|e| e.id == id) else { return };
        let gone = self.scans.remove(at);
        gone.scan.cancel();
        self.drop_results();
        self.open.retain(|(r, _)| r.scan != id);
        self.reopen.remove(&id);
        if self.compare.as_ref().is_some_and(|(of, _)| *of == id) {
            self.compare = None;
        }
        if self.sel.is_some_and(|r| r.scan == id) {
            self.sel = None;
        }
        // A big tree takes a moment to free.
        let _ = std::thread::Builder::new().spawn(move || drop(gone));
        self.rebuild_tree();
        match self.scans.first() {
            Some(e) if self.sel.is_none() => self.select_with(Ref { scan: e.id, node: 0 }, false, false),
            _ => self.refresh_view(true),
        }
        self.redraw();
    }
}

/// The column that shows a metric.
pub fn metric_col(m: Metric) -> Col {
    match m {
        Metric::Size => Col::Size,
        Metric::Alloc => Col::Alloc,
        Metric::Files => Col::Files,
    }
}

impl View {
    pub fn title(self) -> &'static str {
        match self {
            View::Map => "Treemap",
            View::Chart => "Chart",
            View::Details => "Contents",
            View::Types => "File types",
            View::Ages => "Age of files",
            View::Top => "Largest files",
            View::Owners => "Owners",
            View::History => "History",
            View::Dupes => "Duplicates",
            View::Search => "Search results",
        }
    }
}
