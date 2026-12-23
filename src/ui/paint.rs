//! Draws the frame around the views. Each frame also records the clickable areas it drew.
use std::time::{Duration, Instant};

use crate::core::analysis::{Category, Metric};
use crate::core::scan::State;
use crate::core::store::{NONE, Store, flag};
use crate::core::text::*;
use crate::sys;

use super::actions::shortcut;
use super::app::*;
use super::canvas::{Align, Canvas, R, r};
use super::icons::Icon;
use super::model::ratio;
use super::text::Font;
use super::theme::{Color, mix, with_alpha};

pub const ICON: f32 = 15.0;
pub const SMALL_ICON: f32 = 9.5;

/// How a button looks.
#[derive(Clone, Copy, Default)]
pub struct Look {
    pub icon: Option<Icon>,
    pub strong: bool,
    /// Opens a menu.
    pub menu: bool,
}

impl Look {
    pub fn icon(icon: Icon) -> Self {
        Look { icon: Some(icon), ..Default::default() }
    }
    pub fn strong(icon: Icon) -> Self {
        Look { icon: Some(icon), strong: true, menu: false }
    }
    pub fn menu(self) -> Self {
        Look { menu: true, ..self }
    }
}

/// The picture in front of a name.
pub enum Picture {
    Drive,
    Folder,
    File(Category),
}

impl Picture {
    pub fn of(s: &Store, i: u32) -> Self {
        match s.is_dir(i) {
            true if i == 0 && s.name(0).last() == Some(&s.sep()) => Picture::Drive,
            true => Picture::Folder,
            false => Picture::File(Category::of_file(s.name(i))),
        }
    }
}

impl App {
    pub fn bar_fill(&self, g: &mut Canvas, a: R, part: f64, c: Color) {
        if part > 0.0 && a.w > 0.0 {
            let w = (a.w * part.min(1.0) as f32).max(2.0);
            g.round(r(a.x, a.y, w, a.h), 3.0, c);
        }
    }

    pub fn picture(&self, g: &mut Canvas, p: &Picture, x: f32, y: f32, size: f32) {
        let t = self.theme;
        let k = size / 16.0;
        let at = |a: f32, b: f32, w: f32, h: f32| r(x + a * k, y + b * k, w * k, h * k);
        match p {
            Picture::Folder => {
                let c = if t.dark { 0xFFE0B04A } else { 0xFFE8AE34 };
                g.round(at(1.0, 2.0, 7.0, 6.0), 1.5 * k, mix(c, 0xFF000000, 0.18));
                g.round(at(1.0, 4.0, 14.0, 10.0), 1.5 * k, c);
            }
            Picture::Drive => {
                g.round(at(1.0, 4.0, 14.0, 9.0), 2.0 * k, t.muted);
                g.round(at(2.0, 5.0, 12.0, 4.0), 1.0 * k, mix(t.muted, t.panel, 0.45));
                let (cx, cy) = at(11.0, 10.0, 2.0, 2.0).center();
                g.disc(cx, cy, 1.1 * k, t.accent);
            }
            Picture::File(category) => {
                let c = t.category[*category as usize];
                g.round(at(2.0, 1.0, 12.0, 14.0), 2.0 * k, mix(c, t.panel, 0.62));
                g.fill(at(4.5, 5.0, 7.0, 1.0), c);
                g.fill(at(4.5, 8.0, 7.0, 1.0), c);
                g.fill(at(4.5, 11.0, 4.0, 1.0), c);
            }
        }
    }

    pub fn button(&mut self, g: &mut Canvas, a: R, id: Id, label: &str, look: Look, tip: &str) {
        let t = self.theme;
        let hot = self.is_hot(id);
        if look.strong {
            g.round(a, 6.0, if hot { mix(t.accent, t.text, 0.12) } else { t.accent });
        } else if hot {
            g.round(a, 6.0, t.hover);
        }
        let ink = if look.strong { t.accent_text } else { t.text };
        let mut x = a.x + 11.0;
        if let Some(icon) = look.icon {
            let only = label.is_empty() && !look.menu;
            g.icon(icon, if only { a } else { r(a.x + 8.0, a.y, 20.0, a.h) }, ink, ICON);
            x = a.x + 34.0;
        }
        let end = if look.menu { 20.0 } else { 6.0 };
        g.text(label, r(x, a.y, a.right() - x - end, a.h), ink, if look.strong { Font::Semi } else { Font::Body }, Align::Left);
        if look.menu {
            g.icon(Icon::Down, r(a.right() - 22.0, a.y + 1.0, 16.0, a.h), ink, SMALL_ICON);
        }
        self.hot(a, id, tip);
    }

    pub fn scrollbar(&mut self, g: &mut Canvas, track: R, id: Id) {
        let bar = if id == Id::TreeBar { self.tree_scroll } else { self.table_scroll };
        if bar.limit() <= 0.5 {
            return;
        }
        let thumb = bar.thumb(track);
        let live = self.is_hot(id) || self.drag == Some(id);
        let w = if live { 8.0 } else { 5.0 };
        g.round(r(track.right() - w - 2.0, thumb.y, w, thumb.h), w / 2.0, with_alpha(self.theme.muted, if live { 0.75 } else { 0.42 }));
        self.hot(track, id, "");
    }

    pub fn paint_empty(&self, g: &mut Canvas, a: R, icon: Icon, title: &str, text: &str) {
        let t = self.theme;
        let y = a.y + a.h * 0.40;
        g.icon(icon, r(a.x, y - 62.0, a.w, 44.0), with_alpha(t.muted, 0.7), 34.0);
        g.text(title, r(a.x + 16.0, y - 12.0, a.w - 32.0, 26.0), t.text, Font::Title, Align::Center);
        g.text(text, r(a.x + 16.0, y + 16.0, a.w - 32.0, 20.0), t.muted, Font::Body, Align::Center);
    }

    /// `part` is None when nobody knows how long it takes.
    pub fn paint_progress(&mut self, g: &mut Canvas, a: R, part: Option<f64>, label: &str) {
        let t = self.theme;
        let w = (a.w - 60.0).min(360.0);
        let track = r(a.x + (a.w - w) / 2.0, a.y + a.h * 0.42, w, 6.0);
        g.text(label, r(a.x + 16.0, track.y - 30.0, a.w - 32.0, 22.0), t.text, Font::Body, Align::Center);
        g.round(track, 3.0, t.track);
        match part {
            Some(p) => self.bar_fill(g, track, p, t.accent),
            None => {
                // A piece that glides back and forth.
                let at = 0.5 - 0.5 * (self.started.elapsed().as_secs_f32() / 1.6 * std::f32::consts::TAU).cos();
                g.round(r(track.x + at * w * 0.72, track.y, w * 0.28, 6.0), 3.0, t.accent);
                self.animating = true;
            }
        }
    }

    // ---- Frame ---------------------------------------------------------------------------------

    pub fn paint(&mut self, g: &mut Canvas) {
        let now = Instant::now();
        let dt = self.last_frame.map_or(0.016, |l| (now - l).as_secs_f32().min(0.05));
        self.last_frame = Some(now);
        self.dirty = false;
        self.animating = false;
        self.hots.clear();
        for s in [&mut self.tree_scroll, &mut self.table_scroll] {
            let d = s.target - s.pos;
            if d.abs() < 0.5 {
                s.pos = s.target;
            } else {
                s.pos += d * (1.0 - (-dt * 22.0).exp());
                self.animating = true;
            }
        }
        let (w, h) = g.size();
        g.unclip();
        g.fill(r(0.0, 0.0, w, h), self.theme.window);
        self.tree_body = R::default();
        self.table_body = R::default();
        self.map.area = R::default();
        self.search_rect = R::default();

        self.paint_toolbar(g, r(0.0, 0.0, w, 52.0));
        let main = r(8.0, 52.0, w - 16.0, h - 52.0 - 28.0);
        if self.scans.is_empty() {
            self.paint_start(g, main);
        } else {
            let least = main.x + 260.0;
            let split = (main.x + main.w * self.settings.split).clamp(least, (main.right() - 320.0).max(least));
            let drives = (34.0 + self.drives.len() as f32 * 34.0).min(main.h * 0.3);
            let left = split - main.x - 3.0;
            self.paint_tree(g, r(main.x, main.y, left, main.h - drives - 6.0));
            self.paint_drives(g, r(main.x, main.bottom() - drives, left, drives));
            self.hot(r(split - 4.0, main.y, 8.0, main.h), Id::Splitter, "");
            let right = r(split + 3.0, main.y, main.right() - split - 3.0, main.h);
            g.round(right, 8.0, self.theme.panel);
            g.outline(right, 8.0, self.theme.border, 1.0);
            self.paint_header(g, r(right.x, right.y, right.w, 78.0));
            self.paint_tabs(g, r(right.x, right.y + 78.0, right.w, 38.0));
            self.paint_view(g, r(right.x + 1.0, right.y + 117.0, right.w - 2.0, right.h - 118.0));
        }
        self.paint_status(g, r(0.0, h - 28.0, w, 28.0));
        self.paint_overlay(g);
        self.paint_toast(g, w, h);
        // The plot's tip follows the pointer from point to point.
        if let (Some(Hot { id: Id::HistoryPlot(_), .. }), Some((x, y))) = (&self.hover, self.mouse) {
            self.hover = self.hots.iter().rev().find(|h| h.r.has(x, y)).cloned();
        }
        self.paint_tip(g, w, h);
    }

    // ---- Start page ----------------------------------------------------------------------------

    fn used(v: &sys::Volume) -> f64 {
        ratio(v.total.saturating_sub(v.free), v.total)
    }

    fn free_text(v: &sys::Volume) -> String {
        format!("{} free of {}", format_size(v.free, Unit::Auto), format_size(v.total, Unit::Auto))
    }

    fn paint_used(&self, g: &mut Canvas, a: R, v: &sys::Volume) {
        let t = self.theme;
        let used = Self::used(v);
        g.round(a, 4.0, t.track);
        self.bar_fill(g, a, used, if used > 0.92 { t.danger } else { t.accent });
    }

    fn paint_start(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let w = (a.w - 40.0).min(760.0);
        let x = a.x + (a.w - w) / 2.0;
        let per_row = if w > 560.0 { 2 } else { 1 };
        let (card_w, card_h) = ((w - 14.0 * (per_row - 1) as f32) / per_row as f32, 92.0);
        // Only as many as fit; the Scan menu has them all.
        let fit = (((a.h - 170.0) / (card_h + 14.0)).max(1.0) as usize) * per_row;
        let shown = self.drives.len().min(fit);
        let rows = shown.div_ceil(per_row) as f32;
        let all = 92.0 + rows * (card_h + 14.0) + 60.0;
        let mut y = a.y + ((a.h - all) * 0.4).max(16.0);
        g.text("What is taking up your space?", r(x, y, w, 36.0), t.text, Font::Big, Align::Left);
        let hint = "Pick a drive to scan, choose a folder, or drop one onto this window.";
        g.text(hint, r(x, y + 38.0, w, 22.0), t.muted, Font::Body, Align::Left);
        y += 84.0;
        for i in 0..shown {
            let v = self.drives[i].clone();
            let c = r(x + (i % per_row) as f32 * (card_w + 14.0), y + (i / per_row) as f32 * (card_h + 14.0), card_w, card_h);
            let hot = self.is_hot(Id::Card(i));
            g.round(c, 10.0, if hot { t.hover } else { t.raised });
            g.outline(c, 10.0, if hot { t.accent } else { t.border }, 1.0);
            self.picture(g, &Picture::Drive, c.x + 16.0, c.y + 16.0, 32.0);
            g.text(&self.drive_name(i), r(c.x + 62.0, c.y + 14.0, c.w - 78.0, 20.0), t.text, Font::Semi, Align::Left);
            g.text(&Self::free_text(&v), r(c.x + 62.0, c.y + 34.0, c.w - 78.0, 18.0), t.muted, Font::Small, Align::Left);
            self.paint_used(g, r(c.x + 16.0, c.y + 66.0, c.w - 32.0, 8.0), &v);
            self.hot(c, Id::Card(i), "");
        }
        y += rows * (card_h + 14.0) + 6.0;
        self.button(g, r(x, y, 150.0, 34.0), Id::Pick, "Choose folder…", Look::strong(Icon::Folder), "");
        self.button(g, r(x + 160.0, y, 176.0, 34.0), Id::OpenSaved, "Open a saved scan…", Look::icon(Icon::Open), "");
    }

    // ---- Toolbar -------------------------------------------------------------------------------

    fn paint_toolbar(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let (y, h) = (a.y + 9.0, 34.0);
        let mut x = 8.0;
        let tip = format!("Scan a drive or folder ({})", shortcut("O"));
        self.button(g, r(x, y, 92.0, h), Id::Scan, "Scan", Look::strong(Icon::Add).menu(), &tip);
        x += 100.0;
        let some = !self.scans.is_empty();
        let narrow = a.w < 1080.0;
        if some {
            let running = self.current().is_some_and(|e| e.scan.running());
            let w = if narrow { 34.0 } else { 92.0 };
            let (icon, label, tip) =
                if running { (Icon::Stop, "Stop", "Stop scanning (Esc)") } else { (Icon::Refresh, "Refresh", "Scan again (F5)") };
            self.button(g, r(x, y, w, h), Id::StopRefresh, if narrow { "" } else { label }, Look::icon(icon), tip);
            x += w + 10.0;
            let seg = r(x, y, 166.0, h);
            g.round(seg, 7.0, t.raised);
            g.outline(seg, 7.0, t.border, 1.0);
            let mut sx = x + 2.0;
            for (m, name, w, tip) in [
                (Metric::Size, "Size", 48.0, "Compare by file size"),
                (Metric::Alloc, "On disk", 64.0, "Compare by space really used on disk"),
                (Metric::Files, "Files", 50.0, "Compare by number of files"),
            ] {
                let b = r(sx, y + 3.0, w - 1.0, h - 6.0);
                self.choice(g, b, Id::Metric(m), name, self.settings.metric == m, tip);
                sx += w;
            }
            x += 174.0;
            let unit = ["Auto", "Bytes", "KB", "MB", "GB", "TB"][self.unit() as usize];
            self.button(g, r(x, y, 72.0, h), Id::Unit, unit, Look::default().menu(), "Unit for sizes");
            x += 76.0;
            let w = if narrow { 54.0 } else { 100.0 };
            self.button(
                g,
                r(x, y, w, h),
                Id::Expand,
                if narrow { "" } else { "Expand" },
                Look::icon(Icon::Levels).menu(),
                "Open the tree to a level",
            );
            x += w + 8.0;
        }
        let mut right = a.right() - 8.0;
        let theme = if t.dark { (Icon::Sun, "Light theme") } else { (Icon::Moon, "Dark theme") };
        let export = format!("Export ({})", shortcut("E"));
        for (id, icon, tip) in [(Id::More, Icon::More, "More"), (Id::Theme, theme.0, theme.1), (Id::Export, Icon::Export, &export)] {
            if id != Id::Export || some {
                self.button(g, r(right - 34.0, y, 34.0, h), id, "", Look::icon(icon), tip);
                right -= 36.0;
            }
        }
        if some && right - x > 130.0 {
            let sw = (right - x - 6.0).min(300.0);
            let b = r(right - sw - 4.0, y, sw, h);
            let focus = self.search_focus;
            g.round(b, 7.0, t.raised);
            g.outline(b, 7.0, if focus { t.accent } else { t.border }, 1.0);
            g.icon(Icon::Search, r(b.x + 6.0, b.y, 24.0, b.h), t.muted, ICON);
            self.search_rect = r(b.x + 34.0, b.y + 7.0, b.w - 64.0, b.h - 14.0);
            self.caret = self.search.paint(g, t, self.search_rect, focus, "Search files and folders");
            self.hot(b, Id::Search, "");
            if !self.search.text.is_empty() {
                let c = r(b.right() - 28.0, b.y + 5.0, 24.0, 24.0);
                if self.is_hot(Id::ClearSearch) {
                    g.round(c, 5.0, t.hover);
                }
                g.icon(Icon::Close, c, t.muted, SMALL_ICON);
                self.hot(c, Id::ClearSearch, "Clear");
            }
        }
    }

    /// One of several choices next to each other.
    pub fn choice(&mut self, g: &mut Canvas, a: R, id: Id, label: &str, on: bool, tip: &str) {
        let t = self.theme;
        if on {
            g.round(a, 5.0, t.selection);
        } else if self.is_hot(id) {
            g.round(a, 5.0, t.hover);
        }
        g.text(label, a, if on { t.text } else { t.muted }, if on { Font::Semi } else { Font::Body }, Align::Center);
        self.hot(a, id, tip);
    }

    // ---- Tree ----------------------------------------------------------------------------------

    /// The title of a column with the arrow of the sorted one.
    pub fn column_head(&mut self, g: &mut Canvas, a: R, id: Id, title: &str, right: bool, sorted: Option<bool>) {
        let t = self.theme;
        if self.is_hot(id) {
            g.round(a.inset(2.0, 3.0), 5.0, t.hover);
        }
        if let Some(down) = sorted {
            let w = g.width_of(title, Font::Small);
            let x = if right { a.right() - 24.0 - w } else { a.x + 12.0 + w };
            g.icon(if down { Icon::Down } else { Icon::SortUp }, r(x, a.y, 14.0, a.h), t.accent, SMALL_ICON);
        }
        let ink = if sorted.is_some() { t.text } else { t.muted };
        g.text(title, a.inset(8.0, 0.0), ink, Font::Small, if right { Align::Right } else { Align::Left });
    }

    fn paint_tree(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        g.round(a, 8.0, t.panel);
        g.outline(a, 8.0, t.border, 1.0);

        // The widest set that still leaves a comfortable name column; dragging the divider shows more.
        let metric = self.settings.metric;
        let (size, alloc, files) = ((Col::Size, "Size", 80.0), (Col::Alloc, "On disk", 80.0), (Col::Files, "Files", 70.0));
        let mut wish = match metric {
            Metric::Size => vec![size],
            Metric::Alloc => vec![alloc, size],
            Metric::Files => vec![files, size],
        };
        if self.compare.is_some() {
            wish.push((Col::Change, "Change", 84.0));
        }
        wish.push((Col::Percent, "%", 56.0));
        wish.extend([files, alloc].into_iter().filter(|c| c.0 != super::model::metric_col(metric)));
        wish.extend([(Col::Modified, "Modified", 122.0), (Col::Dirs, "Folders", 64.0)]);
        let mut left = a.w - 14.0 - 190.0;
        let mut cols = Vec::new();
        for c in wish {
            if c.2 > left {
                break;
            }
            left -= c.2;
            cols.push(c);
        }
        let name_w = a.w - 14.0 - cols.iter().map(|c| c.2).sum::<f32>();
        let (by, down) = self.tree_sort;
        let mut x = a.x + 4.0;
        for (i, (col, title, w)) in std::iter::once(&(Col::Name, "Name", name_w)).chain(&cols).enumerate() {
            let h = r(x, a.y + 2.0, *w, HEAD_H - 2.0);
            self.column_head(g, h, Id::TreeHead(*col), title, i > 0, (by == *col).then_some(down));
            self.hot(h, Id::TreeHead(*col), "");
            x += w;
        }
        g.fill(r(a.x + 1.0, a.y + HEAD_H, a.w - 2.0, 1.0), t.border);

        let body = r(a.x + 1.0, a.y + HEAD_H + 1.0, a.w - 2.0, a.h - HEAD_H - 5.0);
        self.tree_body = body;
        self.tree_scroll.set_view(body.h);
        let first = (self.tree_scroll.pos / ROW_H) as usize;
        let last = (first + (body.h / ROW_H) as usize + 2).min(self.rows.len());
        g.clip(body);
        for i in first..last {
            let row = self.rows[i];
            let Some(e) = self.entry(row.at.scan) else { continue };
            let (scan, saved) = (e.scan.clone(), e.saved);
            let s = scan.store();
            let n = row.at.node;
            let line = r(body.x + 3.0, body.y - self.tree_scroll.pos + i as f32 * ROW_H, body.w - 13.0, ROW_H);
            let picked = !row.group && self.sel == Some(row.at);
            if picked {
                g.round(line.inset(0.0, 1.0), 5.0, if self.tree_focus { t.selection } else { mix(t.selection, t.panel, 0.45) });
            } else if self.is_hot(Id::TreeRow(i)) {
                g.round(line.inset(0.0, 1.0), 5.0, t.hover);
            }
            self.hot(line, Id::TreeRow(i), "");

            let dir = s.is_dir(n);
            let parent = if row.group { n } else { s.parent(n) };
            let value = match metric {
                Metric::Size => row.size,
                Metric::Alloc => row.alloc,
                Metric::Files => u64::from(row.files),
            };
            let share = if parent == NONE { 1.0 } else { ratio(value, metric.of(s, parent)) };
            let mut x = line.x + 2.0 + (row.depth as f32 * 16.0).min(name_w * 0.55);
            let name_end = a.x + 4.0 + name_w - 6.0;
            if row.hidden == 0 {
                let strength = if t.dark { [0.42, 0.62] } else { [0.50, 0.75] }[usize::from(picked)];
                let area = r(x + 18.0, line.y + 3.0, name_end - x - 18.0, ROW_H - 6.0);
                self.bar_fill(g, area, share, with_alpha(t.bar, strength));
            }
            if row.can_open {
                let c = r(x, line.y, 18.0, ROW_H);
                let ink = if self.is_hot(Id::TreeChevron(i)) { t.text } else { t.muted };
                g.icon(if row.open { Icon::Down } else { Icon::Right }, c, ink, SMALL_ICON);
                self.hot(c, Id::TreeChevron(i), "");
            }
            x += 20.0;
            if row.group {
                g.icon(Icon::Copies, r(x, line.y, 18.0, ROW_H), t.muted, ICON);
            } else {
                self.picture(g, &Picture::of(s, n), x + 1.0, line.y + 5.0, 16.0);
            }
            x += 24.0;
            let flags = if row.group { 0 } else { s.flags(n) };
            let name = if row.group {
                let what = if row.hidden > 0 {
                    "more files not listed"
                } else if row.files == 1 {
                    "file"
                } else {
                    "files"
                };
                format!("{} {what}", format_count(u64::from(row.files)))
            } else {
                let more = if n == 0 && saved {
                    format!("  (saved {})", format_date(scan.finished_at(), false))
                } else if flags & flag::DENIED != 0 {
                    "  – no access".into()
                } else if flags & flag::LINK != 0 {
                    "  – link".into()
                } else {
                    String::new()
                };
                s.show_name(n).into_owned() + &more
            };
            let quiet = row.group || flags & (flag::DENIED | flag::LINK) != 0;
            let font = if share >= 0.5 && dir && !row.group { Font::Semi } else { Font::Body };
            g.text(&name, r(x, line.y, name_end - x, ROW_H), if quiet { t.muted } else { t.text }, font, Align::Left);

            let mut x = a.x + 4.0 + name_w;
            for (col, _, w) in cols.iter().filter(|_| row.hidden == 0) {
                let mut ink = if *col == by { t.text } else { t.muted };
                let text = match col {
                    Col::Size => self.size_text(row.size),
                    Col::Alloc => self.size_text(row.alloc),
                    Col::Percent => format_percent(share),
                    Col::Files if dir => format_count(u64::from(row.files)),
                    Col::Dirs if dir && !row.group => format_count(u64::from(s.dirs(n))),
                    Col::Modified if !row.group => format_date(s.mtime(n), true),
                    Col::Change if !row.group && self.compare.as_ref().is_some_and(|c| c.0 == row.at.scan) => {
                        let c = self.change_cell(n);
                        ink = self.change_ink(c.change, ink);
                        c.text
                    }
                    _ => String::new(),
                };
                g.text(&text, r(x + 2.0, line.y, w - 8.0, ROW_H), ink, Font::Body, Align::Right);
                x += w;
            }
        }
        g.unclip();
        self.tree_track = r(body.right() - 11.0, body.y + 2.0, 11.0, body.h - 2.0);
        self.scrollbar(g, self.tree_track, Id::TreeBar);
    }

    pub fn change_ink(&self, change: i8, normal: Color) -> Color {
        match change {
            0 => normal,
            1.. => self.theme.danger,
            _ => self.theme.good,
        }
    }

    fn paint_drives(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        g.round(a, 8.0, t.panel);
        g.outline(a, 8.0, t.border, 1.0);
        g.text("Drives", r(a.x + 12.0, a.y + 4.0, 200.0, 20.0), t.muted, Font::Small, Align::Left);
        let mut y = a.y + 26.0;
        for i in 0..self.drives.len() {
            if y + 32.0 > a.bottom() {
                break;
            }
            let v = self.drives[i].clone();
            let line = r(a.x + 4.0, y, a.w - 8.0, 32.0);
            if self.is_hot(Id::Drive(i)) {
                g.round(line, 5.0, t.hover);
            }
            self.picture(g, &Picture::Drive, line.x + 8.0, y + 8.0, 16.0);
            let name_w = (a.w * 0.32).min(150.0);
            g.text(&self.drive_name(i), r(line.x + 32.0, y, name_w - 4.0, 32.0), t.text, Font::Body, Align::Left);
            let free = Self::free_text(&v);
            let fw = g.width_of(&free, Font::Small) + 14.0;
            g.text(&free, r(line.right() - fw, y, fw - 8.0, 32.0), t.muted, Font::Small, Align::Right);
            let track = r(line.x + 36.0 + name_w, y + 12.0, line.w - name_w - fw - 46.0, 8.0);
            if track.w > 30.0 {
                self.paint_used(g, track, &v);
            }
            let tip = format!("Scan {}  •  {}  •  {} used", show(&v.root), v.file_system, format_percent(Self::used(&v)));
            self.hot(line, Id::Drive(i), tip);
            y += 34.0;
        }
    }

    // ---- Selected folder -----------------------------------------------------------------------

    fn paint_header(&mut self, g: &mut Canvas, a: R) {
        let (Some(scan), Some(sel)) = (self.current_scan(), self.sel) else { return };
        let t = self.theme;
        let s = scan.store();
        // The path as clickable parts; the beginning is dropped when it does not fit.
        let mut chain: Vec<u32> = s.up(sel.node).collect();
        chain.reverse();
        let top = sel.node == 0;
        let up = r(a.x + 8.0, a.y + 8.0, 28.0, 28.0);
        if !top && self.is_hot(Id::Up) {
            g.round(up, 6.0, t.hover);
        }
        g.icon(Icon::Up, up, if top { with_alpha(t.muted, 0.4) } else { t.text }, ICON);
        if !top {
            self.hot(up, Id::Up, "Up one folder (Backspace)");
        }
        let space = a.w - 56.0;
        // Only the last parts can be visible, however deep the folder is.
        let mut parts = Vec::new();
        let mut total = 20.0;
        for n in chain.iter().rev() {
            let w = (g.width_of(&s.show_name(*n), Font::Semi) + 14.0).min(if parts.is_empty() { space * 0.8 } else { 260.0 });
            if !parts.is_empty() && total + w + 14.0 > space {
                break;
            }
            total += w + 14.0;
            parts.push((*n, w));
        }
        parts.reverse();
        let mut x = a.x + 42.0;
        if parts.len() < chain.len() {
            g.text("…", r(x, a.y + 8.0, 18.0, 28.0), t.muted, Font::Body, Align::Left);
            x += 20.0;
        }
        for (i, (n, w)) in parts.iter().enumerate() {
            let c = r(x, a.y + 9.0, w.min(a.right() - x - 8.0), 26.0);
            let last = i + 1 == parts.len();
            if self.is_hot(Id::Crumb(*n)) {
                g.round(c, 5.0, t.hover);
            }
            let (ink, font) = if last { (t.text, Font::Semi) } else { (t.muted, Font::Body) };
            g.text(&s.show_name(*n), c.inset(6.0, 0.0), ink, font, Align::Left);
            self.hot(c, Id::Crumb(*n), "");
            x += w;
            if !last {
                g.icon(Icon::Right, r(x, a.y + 9.0, 14.0, 27.0), t.muted, SMALL_ICON);
                x += 14.0;
            }
        }

        let n = sel.node;
        let mut stats = vec![("Size", self.size_text(s.size(n))), ("On disk", self.size_text(s.alloc(n)))];
        if s.is_dir(n) {
            stats.push(("Files", format_count(u64::from(s.files(n)))));
            stats.push(("Folders", format_count(u64::from(s.dirs(n)))));
        }
        stats.push(("Last change", format_date(s.mtime(n), true)));
        let mut x = a.x + 14.0;
        for (label, value) in stats {
            let (lw, vw) = (g.width_of(label, Font::Small) + 6.0, g.width_of(&value, Font::Semi) + 20.0);
            if x + lw + vw > a.right() {
                break;
            }
            g.text(label, r(x, a.y + 44.0, lw + 2.0, 22.0), t.muted, Font::Small, Align::Left);
            g.text(&value, r(x + lw, a.y + 43.0, vw, 22.0), t.text, Font::Semi, Align::Left);
            x += lw + vw;
        }
    }

    fn paint_tabs(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let tabs = [
            (Icon::Map, "Treemap"),
            (Icon::Pie, "Chart"),
            (Icon::List, "Contents"),
            (Icon::Tag, "Types"),
            (Icon::Clock, "Age"),
            (Icon::Sort, "Largest"),
            (Icon::People, "Owners"),
            (Icon::History, "History"),
            (Icon::Copies, "Duplicates"),
            (Icon::Search, "Search"),
        ];
        let widths = tabs.map(|(_, name)| g.width_of(name, Font::Semi) + 40.0);
        let compact = widths.iter().sum::<f32>() > a.w - 12.0;
        let mut x = a.x + 6.0;
        for ((view, (icon, name)), w) in View::ALL.into_iter().zip(tabs).zip(widths) {
            let on = self.view == view;
            let label = !compact || on;
            let b = r(x, a.y + 2.0, if label { w } else { 34.0 }, a.h - 6.0);
            if self.is_hot(Id::Tab(view)) && !on {
                g.round(b, 6.0, t.hover);
            }
            g.icon(icon, r(b.x + 8.0, b.y, 18.0, b.h), if on { t.accent } else { t.muted }, ICON);
            if label {
                let (ink, font) = if on { (t.text, Font::Semi) } else { (t.muted, Font::Body) };
                g.text(name, r(b.x + 31.0, b.y, b.w - 32.0, b.h), ink, font, Align::Left);
            }
            if on {
                g.round(r(b.x + 8.0, a.bottom() - 3.0, b.w - 16.0, 3.0), 1.5, t.accent);
            }
            self.hot(b, Id::Tab(view), if label { "" } else { name });
            x += b.w;
        }
        g.fill(r(a.x + 1.0, a.bottom() - 0.5, a.w - 2.0, 1.0), t.border);
    }

    // ---- Bottom line and what floats above -----------------------------------------------------

    fn paint_status(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let Some((id, saved, scan)) = self.current().map(|e| (e.id, e.saved, e.scan.clone())) else {
            return g.text("Ready", a.inset(14.0, 0.0), t.muted, Font::Small, Align::Left);
        };
        let s = scan.store();
        let volume = scan.volume();
        let mut left = Vec::new();
        if scan.running() {
            left.push(format!("Scanning…  {} files", format_count(u64::from(s.files(0)))));
            left.push(format_size(s.size(0), Unit::Auto));
            left.push(format_duration(scan.seconds()));
            left.push(scan.current_path());
            if scan.root() == volume.root {
                let part = ratio(s.alloc(0), volume.total.saturating_sub(volume.free)) as f32 * 0.98;
                g.fill(r(0.0, a.y, a.w * part, 2.0), t.accent);
            }
        } else {
            left.push(format!("{} files", format_count(u64::from(s.files(0)))));
            left.push(format!("{} folders", format_count(u64::from(s.dirs(0)))));
            left.push(if saved {
                format!("saved scan from {}", format_date(scan.finished_at(), true))
            } else {
                format!("scanned in {} ({})", format_duration(scan.seconds()), scan.method())
            });
            if scan.state() == State::Cancelled {
                left.push("stopped early, totals are incomplete".into());
            }
            for (n, what) in [(&scan.denied, "folders without access"), (&scan.excluded, "skipped")] {
                let n = n.load(std::sync::atomic::Ordering::Relaxed);
                if n > 0 {
                    left.push(format!("{} {what}", format_count(n)));
                }
            }
        }
        let mut end = a.right() - 14.0;
        if volume.total > 0 {
            let text = format!("{}  {}", show(&volume.root), Self::free_text(&volume));
            let w = g.width_of(&text, Font::Small) + 8.0;
            g.text(&text, r(end - w, a.y, w, a.h), t.muted, Font::Small, Align::Right);
            end -= w + 10.0;
        }
        if let Some((_, c)) = self.compare.as_ref().filter(|(of, _)| *of == id) {
            let label = format!("Compared with {}", format_date(c.before().finished_at(), true));
            let w = g.width_of(&label, Font::Small) + 38.0;
            let b = r(end - w, a.y + 4.0, w, 20.0);
            g.round(b, 5.0, if self.is_hot(Id::StopCompare) { t.hover } else { t.selection });
            g.text(&label, r(b.x + 9.0, b.y, w - 28.0, b.h), t.text, Font::Small, Align::Left);
            g.icon(Icon::Close, r(b.right() - 22.0, b.y, 16.0, b.h), t.text, 8.0);
            self.hot(b, Id::StopCompare, "Stop comparing");
            end -= w + 10.0;
        }
        g.text(&left.join("  •  "), r(a.x + 14.0, a.y, end - a.x - 14.0, a.h), t.muted, Font::Small, Align::Left);
    }

    fn paint_toast(&mut self, g: &mut Canvas, w: f32, h: f32) {
        let Some(toast) = &self.toast else { return };
        let dark = self.theme.dark;
        let tw = (g.width_of(&toast.text, Font::Body) + 84.0).min(w - 40.0);
        // Long messages, such as a path that could not be opened, get more lines instead of dots.
        let lines = g.fonts.wrap(&toast.text, Font::Body, tw - 80.0);
        let a = r((w - tw) / 2.0, h - 64.0 - lines.len() as f32 * 20.0, tw, 20.0 + lines.len() as f32 * 20.0);
        let first = r(a.x, a.y, a.w, 40.0);
        g.round(a, 9.0, if dark { 0xFF303940 } else { 0xFF20302A });
        let (icon, ink) = if toast.error { (Icon::Warning, 0xFFFF9C8F) } else { (Icon::Check, 0xFF62D9A6) };
        g.icon(icon, r(first.x + 12.0, first.y, 22.0, first.h), ink, ICON);
        for (i, line) in lines.iter().enumerate() {
            g.text(line, r(a.x + 42.0, a.y + 10.0 + i as f32 * 20.0, a.w - 78.0, 20.0), 0xFFF3F7F5, Font::Body, Align::Left);
        }
        g.icon(Icon::Close, r(first.right() - 32.0, first.y, 22.0, first.h), 0xFFB6C3BE, SMALL_ICON);
        if self.overlay.is_none() {
            self.hot(a, Id::ToastClose, "");
        }
    }

    /// What the pointer rests on, in a few words.
    fn tip(&self) -> Option<(String, Option<Color>)> {
        let hover = self.hover.as_ref()?;
        if hover.id == Id::Map {
            return self.map_tip();
        }
        let ready = matches!(hover.id, Id::HistoryPlot(_)) || self.hover_since.elapsed() + Duration::from_millis(5) >= TIP_DELAY;
        (ready && !hover.tip.is_empty()).then(|| (hover.tip.clone(), None))
    }

    fn map_tip(&self) -> Option<(String, Option<Color>)> {
        let (map, a, (mx, my)) = (self.map.map.as_ref()?, self.map.area, self.mouse?);
        let scan = self.scan_of(self.map.scan)?;
        let s = scan.store();
        let i = map.hit((mx - a.x) * map.width as f32 / a.w, (my - a.y) * map.height as f32 / a.h)?;
        if i.tiny > 0 {
            let (n, value) = (format_count(u64::from(i.tiny)), self.metric_text(i.value));
            return Some((format!("{n} small items\n{value} together, too small to draw one by one\n{}", s.show_path(i.node)), None));
        }
        let share = format_percent(ratio(i.value, self.map.metric.of(s, map.root)));
        let mut text = format!("{}\n{}  •  {share} of this folder", s.show_name(i.node), self.size_text(s.size(i.node)));
        if i.dir {
            text += &format!("\n{} files", format_count(u64::from(s.files(i.node))));
        }
        if s.parent(i.node) != NONE {
            text += &format!("\n{}", s.show_path(s.parent(i.node)));
        }
        Some((text, (!i.dir).then(|| self.theme.category[Category::of_file(s.name(i.node)) as usize])))
    }

    fn paint_tip(&mut self, g: &mut Canvas, w: f32, h: f32) {
        let (None, Some((mx, my)), Some((text, color))) = (self.drag, self.mouse, self.tip()) else { return };
        let t = self.theme;
        let lines: Vec<&str> = text.split('\n').collect();
        let font = |i: usize| if i == 0 { Font::Semi } else { Font::Small };
        let widest = lines.iter().enumerate().map(|(i, l)| g.width_of(l, font(i))).fold(0.0, f32::max);
        let stripe = if color.is_some() { 6.0 } else { 0.0 };
        let tw = (widest + 24.0 + stripe).min(460.0).min(w - 16.0);
        let th = lines.len() as f32 * 18.0 + 12.0;
        let x = if mx + 16.0 + tw > w - 6.0 { (mx - tw - 10.0).max(6.0) } else { mx + 16.0 };
        let y = if my + 20.0 + th > h - 6.0 { (my - th - 10.0).max(6.0) } else { my + 20.0 };
        let a = r(x, y, tw, th);
        g.round(a, 7.0, if t.dark { 0xF5303940 } else { 0xFAFFFFFF });
        g.outline(a, 7.0, if t.dark { 0xFF46525A } else { 0xFFC4D0CA }, 1.0);
        if let Some(c) = color {
            g.round(r(x + 6.0, y + 8.0, 4.0, th - 16.0), 2.0, c);
        }
        for (i, line) in lines.iter().enumerate() {
            let at = r(x + 12.0 + stripe, y + 6.0 + i as f32 * 18.0, tw - 20.0 - stripe, 18.0);
            g.text(line, at, if i == 0 { t.text } else { t.muted }, font(i), Align::Left);
        }
    }
}
