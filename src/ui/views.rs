//! The ten views on the right.
use std::f32::consts::TAU;
use std::sync::atomic::Ordering::Relaxed;

use crate::core::analysis::{Category, Metric};
use crate::core::scan::State;
use crate::core::store::{NONE, Store};
use crate::core::text::*;
use crate::sys;

use super::app::*;
use super::canvas::{Align, Canvas, R, r};
use super::icons::Icon;
use super::model::ratio;
use super::paint::{Look, Picture, SMALL_ICON};
use super::text::Font;
use super::theme::{ink_on, mix, with_alpha};

impl App {
    pub fn paint_view(&mut self, g: &mut Canvas, a: R) {
        let (Some(scan), Some(dir)) = (self.current_scan(), self.folder()) else { return };
        let s = scan.store();
        if scan.state() == State::Failed {
            return self.paint_empty(g, a, Icon::Warning, "This scan did not finish", &scan.error());
        }
        if s.files(dir.node) == 0 && !matches!(self.view, View::History | View::Search) {
            if scan.running() {
                return self.paint_progress(g, a, None, "Scanning…");
            }
            return self.paint_empty(g, a, Icon::Folder, "Nothing in here", "This folder holds no files.");
        }
        match self.view {
            View::Map => self.paint_map(g, a, s),
            View::Chart => self.paint_chart(g, a),
            View::Ages => self.paint_ages(g, a, dir.scan),
            View::History => self.paint_history(g, a, s),
            View::Owners => self.paint_owners(g, a, s, dir),
            View::Dupes => self.paint_dupes(g, a, s, dir),
            View::Search => self.paint_search(g, a, s),
            View::Details | View::Types | View::Top => {
                if self.lines.is_empty() && self.breakdown_busy {
                    return self.paint_progress(g, a, None, "Adding things up…");
                }
                self.paint_table(g, a, s);
            }
        }
    }

    fn paint_owners(&mut self, g: &mut Canvas, a: R, s: &Store, dir: Ref) {
        if self.owners_busy {
            let all = self.owners_of.map_or(1, |o| u64::from(s.files(o.node)));
            let part = ratio(self.owners_done.load(Relaxed), all);
            return self.paint_progress(g, a, Some(part), "Reading who owns each file…");
        }
        if self.owners.is_empty() || self.owners_of != Some(dir) {
            let text = "This reads the owner of every file, so it runs only when you ask.";
            self.paint_empty(g, r(a.x, a.y, a.w, a.h - 40.0), Icon::People, "Who owns these files?", text);
            let b = r(a.x + a.w / 2.0 - 75.0, a.y + (a.h - 40.0) * 0.40 + 50.0, 150.0, 34.0);
            return self.button(g, b, Id::OwnersStart, "Read owners", Look::strong(Icon::People), "");
        }
        self.paint_table(g, a, s);
    }

    fn paint_dupes(&mut self, g: &mut Canvas, a: R, s: &Store, dir: Ref) {
        if self.dupes_busy {
            let p = self.dupes_progress.clone();
            let (stage, done, total) = (p.stage.load(Relaxed), p.bytes_done.load(Relaxed), p.bytes_total.load(Relaxed));
            let mut label: String = match stage {
                0 => "Starting…",
                1 => "Grouping files by size…",
                2 => "Comparing the start of each file…",
                _ => "Comparing complete files…",
            }
            .into();
            if total > 0 {
                label += &format!("  {} of {}", format_size(done, Unit::Auto), format_size(total, Unit::Auto));
            }
            return self.paint_progress(g, a, (stage > 1).then(|| ratio(done, total)), &label);
        }
        let ready = self.dupes_of == Some(dir);
        let mut x = a.x + 10.0;
        let y = a.y + 6.0;
        let look = if ready { Look::icon(Icon::Search) } else { Look::strong(Icon::Search) };
        self.button(g, r(x, y, 140.0, 32.0), Id::DupStart, if ready { "Search again" } else { "Find duplicates" }, look, "");
        x += 148.0;
        let min = match self.settings.dup_min {
            0 | 1 => "Any size".into(),
            n => format!("Larger than {}", format_size(n, Unit::Auto)),
        };
        self.button(g, r(x, y, 154.0, 32.0), Id::DupMin, &min, Look::default().menu(), "Ignore smaller files");
        x += 158.0;
        if ready && !self.lines.is_empty() && a.right() - x > 90.0 {
            self.button(g, r(x, y, 84.0, 32.0), Id::DupSelect, "Select", Look::default().menu(), "Select extra copies");
        }
        let picked = self.picked_nodes();
        if !picked.is_empty() {
            let bytes = picked.iter().map(|n| s.size(*n)).sum();
            let label = format!("Delete {} ({})", format_count(picked.len() as u64), self.size_text(bytes));
            let w = g.width_of(&label, Font::Semi) + 46.0;
            if a.right() - w - 10.0 > x + 88.0 {
                let tip = format!("Move to the {}", sys::TRASH);
                self.button(g, r(a.right() - w - 10.0, y, w, 32.0), Id::DeletePicked, &label, Look::strong(Icon::Delete), &tip);
            }
        }
        let rest = r(a.x, a.y + 44.0, a.w, a.h - 44.0);
        if !ready {
            let text = "Files are compared by their whole content. Nothing is deleted unless you choose it.";
            self.paint_empty(g, rest, Icon::Copies, "Find files you have more than once", text);
        } else if self.lines.is_empty() {
            self.paint_empty(g, rest, Icon::Check, "No duplicates found", "Try a smaller minimum size.");
        } else {
            self.paint_table(g, rest, s);
        }
    }

    fn paint_search(&mut self, g: &mut Canvas, a: R, s: &Store) {
        if !self.search_error.is_empty() {
            return self.paint_empty(g, a, Icon::Info, "Check the search", &self.search_error);
        }
        if self.searched.is_empty() {
            let text = "Try:  *.mp4      size:>1gb older:1y      ext:zip,rar      /^IMG_\\d+/";
            return self.paint_empty(g, a, Icon::Search, "Search inside this scan", text);
        }
        if !self.lines.is_empty() {
            return self.paint_table(g, a, s);
        }
        if self.search_busy {
            return self.paint_progress(g, a, None, "Searching…");
        }
        self.paint_empty(g, a, Icon::Search, "Nothing found", "No file or folder in the selected folder matches.");
    }

    // ---- Treemap -------------------------------------------------------------------------------

    fn paint_map(&mut self, g: &mut Canvas, a: R, s: &Store) {
        const LEGEND: f32 = 30.0;
        let area = r(a.x + 8.0, a.y + 8.0, a.w - 16.0, a.h - LEGEND - 12.0);
        let px = g.px(area);
        let size = ((px[2] - px[0]).max(0) as usize, (px[3] - px[1]).max(0) as usize);
        self.map.area = area;
        self.ensure_map(size.0, size.1, g.scale);
        let map = self.map.map.clone().filter(|_| self.sel.is_some_and(|x| x.scan == self.map.scan));
        match map {
            Some(map) => self.paint_map_items(g, area, s, &map),
            None => self.paint_progress(g, area, None, "Drawing the map…"),
        }
        self.paint_legend(g, r(a.x + 12.0, a.bottom() - LEGEND, a.w - 16.0, LEGEND));
    }

    fn paint_map_items(&mut self, g: &mut Canvas, area: R, s: &Store, map: &crate::core::treemap::Treemap) {
        let t = self.theme;
        g.image(area, &map.pixels, map.width, map.height);
        let (fx, fy) = (area.w / map.width as f32, area.h / map.height as f32);
        let place = |i: &crate::core::treemap::Item| r(area.x + i.r.x * fx, area.y + i.r.y * fy, i.r.w * fx, i.r.h * fy);
        g.clip(area);
        // Labels only where there is room; the first line is the name, the second the size.
        for i in &map.items {
            let q = place(i);
            if i.header {
                let size = if q.w > 130.0 { self.metric_text(i.value) } else { String::new() };
                let sw = if size.is_empty() { 4.0 } else { g.width_of(&size, Font::Small) + 10.0 };
                g.text(&s.show_name(i.node), r(q.x + 6.0, q.y, q.w - sw - 8.0, 18.0), t.text, Font::Small, Align::Left);
                g.text(&size, r(q.right() - sw - 2.0, q.y, sw - 4.0, 18.0), t.muted, Font::Small, Align::Right);
            } else if i.tiny > 0 && q.w > 90.0 && q.h > 22.0 {
                let label = format!("{} small items", format_count(u64::from(i.tiny)));
                self.map_label(g, q, &label, i.value, t.text);
            } else if i.tiny == 0 && !i.dir && q.w > 54.0 && q.h > 19.0 {
                let ink = ink_on(t.category[Category::of_file(s.name(i.node)) as usize]);
                self.map_label(g, q, &s.show_name(i.node), i.value, ink);
            }
        }
        let ring = if t.dark { 0xFFFFFFFF } else { 0xFF101417 };
        if let Some(i) = self.map.pick.and_then(|n| map.find(n)) {
            g.outline(place(i), 2.0, ring, 2.5);
        }
        if let Some((x, y)) = self.mouse.filter(|_| self.is_hot(Id::Map))
            && let Some(i) = map.hit((x - area.x) / fx, (y - area.y) / fy)
        {
            g.outline(place(i), 2.0, with_alpha(ring, 0.8), 1.5);
        }
        g.unclip();
        self.hot(area, Id::Map, "");
    }

    fn map_label(&self, g: &mut Canvas, q: R, name: &str, value: u64, ink: u32) {
        g.text(name, r(q.x + 5.0, q.y + 2.0, q.w - 9.0, 16.0), ink, Font::Small, Align::Left);
        if q.h > 38.0 && q.w > 60.0 {
            g.text(&self.metric_text(value), r(q.x + 5.0, q.y + 17.0, q.w - 9.0, 16.0), with_alpha(ink, 0.85), Font::Small, Align::Left);
        }
    }

    /// With the total of each kind, so colour is never the only clue.
    fn paint_legend(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let known = self.breakdown_of.is_some_and(|b| self.sel.is_some_and(|x| x.scan == b.scan));
        let value = |c: Category| if known { self.breakdown.categories[c as usize].get(self.settings.metric) } else { 0 };
        let kinds: Vec<_> =
            Category::ALL.into_iter().filter(|c| !known || value(*c) > 0).map(|c| (c, self.metric_text(value(c)))).collect();
        let mut need = 0.0;
        for (c, v) in &kinds {
            need += 38.0 + g.width_of(c.name(), Font::Small) + g.width_of(v, Font::Small);
        }
        let values = known && need - 16.0 < a.w;
        let mut x = a.x;
        for (c, v) in &kinds {
            let nw = g.width_of(c.name(), Font::Small);
            let vw = if values { g.width_of(v, Font::Small) + 6.0 } else { 0.0 };
            if x + 16.0 + nw + vw > a.right() {
                break;
            }
            g.round(r(x, a.y + 9.0, 11.0, 11.0), 3.0, t.category[*c as usize]);
            g.text(c.name(), r(x + 16.0, a.y + 4.0, nw + 4.0, 20.0), t.text, Font::Small, Align::Left);
            if values {
                g.text(v, r(x + 21.0 + nw, a.y + 4.0, vw + 4.0, 20.0), t.muted, Font::Small, Align::Left);
            }
            x += 32.0 + nw + vw;
        }
    }

    // ---- Chart ---------------------------------------------------------------------------------

    fn paint_chart(&mut self, g: &mut Canvas, a: R) {
        self.rebuild_chart();
        for (i, (donut, name)) in [(true, "Donut"), (false, "Bars")].into_iter().enumerate() {
            let b = r(a.x + 12.0 + i as f32 * 68.0, a.y + 10.0, 64.0, 28.0);
            self.choice(g, b, Id::Donut(donut), name, self.settings.donut == donut, "");
        }
        let area = r(a.x + 14.0, a.y + 48.0, a.w - 28.0, a.h - 56.0);
        if self.chart.parts.is_empty() || area.h < 60.0 {
            self.chart.shown.clear();
        } else if self.settings.donut {
            self.paint_donut(g, area);
        } else {
            self.paint_bars(g, area);
        }
    }

    fn paint_donut(&mut self, g: &mut Canvas, a: R) {
        let t = self.theme;
        let mut parts = self.chart.parts.clone();
        let (mut rest, mut rest_count, total) = (self.chart.rest, self.chart.rest_count, self.chart.total);
        // Seven slices keep a colour of their own; everything else is one neutral slice.
        while parts.len() > 8 || rest_count > 0 && parts.len() > 7 {
            let p = parts.pop().expect("checked above");
            rest += p.value;
            rest_count += 1;
        }
        let last_is_rest = rest_count > 0;
        if last_is_rest {
            parts.push(ChartPart { node: NONE, name: format!("{} more", format_count(rest_count as u64)), value: rest });
        }
        let color = |i: usize| t.series[if last_is_rest && i + 1 == parts.len() { 7 } else { i }];
        let wide = a.w > 470.0;
        let size = if wide { (a.w * 0.46).min(a.h) } else { a.w.min(a.h * 0.55) };
        let rad = (size / 2.0 - 6.0).max(40.0);
        let (cx, cy) = (a.x + size / 2.0, a.y + if wide { a.h.min(size + 40.0) / 2.0 } else { size / 2.0 });
        let inner = rad * 0.62;
        let sweeps: Vec<f32> = parts.iter().map(|p| ratio(p.value, total) as f32 * TAU).collect();

        let mut over = self.hover.as_ref().and_then(|h| if let Id::ChartItem(i) = h.id { Some(i) } else { None });
        if let Some((dx, dy)) = self.mouse.map(|(x, y)| (x - cx, y - cy)).filter(|_| self.overlay.is_none()) {
            let d = dx.hypot(dy);
            if d > inner && d < rad + 4.0 {
                let angle = dx.atan2(-dy).rem_euclid(TAU);
                let mut end = 0.0;
                over = sweeps.iter().position(|s| {
                    end += s;
                    angle <= end
                });
                if let Some(i) = over {
                    self.hot(r(cx - rad, cy - rad, rad * 2.0, rad * 2.0), Id::ChartItem(i), "");
                }
            }
        }
        let over = over.filter(|i| *i < parts.len());
        let gap = if parts.len() > 1 { 2.0 / rad } else { 0.0 };
        let mut at = 0.0;
        for (i, sweep) in sweeps.iter().enumerate() {
            let c = if over.is_some_and(|o| o != i) { with_alpha(color(i), 0.45) } else { color(i) };
            let outer = rad + if over == Some(i) { 4.0 } else { 0.0 };
            g.arc((cx, cy), (inner, outer), at + gap / 2.0, (sweep - gap).max(0.004), c);
            at += sweep;
        }
        let (big, small) = match over {
            Some(i) => (self.metric_text(parts[i].value), format_percent(ratio(parts[i].value, total))),
            None => (self.metric_text(total), if self.settings.metric == Metric::Files { "files".into() } else { "in total".into() }),
        };
        g.text(&big, r(cx - inner, cy - 20.0, inner * 2.0, 26.0), t.text, Font::Title, Align::Center);
        g.text(&small, r(cx - inner, cy + 5.0, inner * 2.0, 18.0), t.muted, Font::Small, Align::Center);

        let x = if wide { a.x + size + 24.0 } else { a.x };
        let mut y = if wide { (cy - parts.len() as f32 * 15.0).max(a.y) } else { a.y + size + 14.0 };
        for (i, p) in parts.iter().enumerate() {
            let line = r(x, y, a.right() - x, 28.0);
            if line.bottom() > a.bottom() + 6.0 {
                break;
            }
            if over == Some(i) {
                g.round(line, 5.0, t.hover);
            }
            g.round(r(x + 8.0, y + 8.0, 12.0, 12.0), 3.0, color(i));
            g.text(&p.name, r(x + 28.0, y, line.w - 178.0, 28.0), t.text, Font::Body, Align::Left);
            g.text(&self.metric_text(p.value), r(line.right() - 150.0, y, 84.0, 28.0), t.text, Font::Body, Align::Right);
            g.text(&format_percent(ratio(p.value, total)), r(line.right() - 64.0, y, 56.0, 28.0), t.muted, Font::Body, Align::Right);
            self.hot(line, Id::ChartItem(i), "");
            y += 30.0;
        }
        self.chart.shown = parts.iter().map(|p| p.node).collect();
    }

    fn paint_bars(&mut self, g: &mut Canvas, a: R) {
        const ROW: f32 = 30.0;
        let t = self.theme;
        let parts = self.chart.parts.clone();
        let total = self.chart.total;
        let name_w = (a.w * 0.34).min(200.0);
        let fit = ((a.h / ROW) as usize).max(1);
        let count = parts.len() + self.chart.rest_count;
        for (i, p) in parts.iter().enumerate().take(fit) {
            let y = a.y + i as f32 * ROW;
            if i + 1 == fit && count > fit {
                let rest = self.chart.rest + parts[i..].iter().map(|p| p.value).sum::<u64>();
                let text = format!("{} more, {} together", format_count((count - i) as u64), self.metric_text(rest));
                g.text(&text, r(a.x, y, a.w, ROW), t.muted, Font::Body, Align::Left);
                break;
            }
            let line = r(a.x - 4.0, y, a.w + 8.0, ROW);
            if self.is_hot(Id::ChartItem(i)) {
                g.round(line, 5.0, t.hover);
            }
            g.text(&p.name, r(a.x, y, name_w - 10.0, ROW), t.text, Font::Body, Align::Right);
            let w = ((a.w - name_w - 150.0) * ratio(p.value, parts[0].value) as f32).max(2.0);
            g.round(r(a.x + name_w, y + 7.0, w, ROW - 14.0), 4.0, t.accent);
            let label = format!("{}   {}", self.metric_text(p.value), format_percent(ratio(p.value, total)));
            g.text(&label, r(a.x + name_w + w + 8.0, y, 150.0, ROW), t.muted, Font::Small, Align::Left);
            self.hot(line, Id::ChartItem(i), "");
        }
        self.chart.shown = parts.iter().map(|p| p.node).collect();
    }

    fn paint_ages(&mut self, g: &mut Canvas, a: R, scan: u32) {
        let t = self.theme;
        if self.breakdown_of.is_none_or(|b| b.scan != scan) {
            return self.paint_progress(g, a, None, "Adding things up…");
        }
        let a = r(a.x + 18.0, a.y + 14.0, a.w - 36.0, a.h - 20.0);
        g.text("When files were last changed", r(a.x, a.y, a.w, 24.0), t.text, Font::Semi, Align::Left);
        let metric = self.settings.metric;
        let values: Vec<u64> = self.breakdown.ages.iter().map(|(_, s)| s.get(metric)).collect();
        let (big, all) = (values.iter().copied().max().unwrap_or(0), values.iter().sum());
        let row = ((a.h - 40.0) / 9.0).clamp(24.0, 42.0);
        const NAME: f32 = 112.0;
        let mut y = a.y + 34.0;
        for ((name, sum), v) in self.breakdown.ages.iter().zip(values) {
            if y + row > a.bottom() + 6.0 {
                break;
            }
            g.text(name, r(a.x, y, NAME - 10.0, row), t.text, Font::Body, Align::Right);
            let w = if v > 0 { ((a.w - NAME - 220.0).max(20.0) * ratio(v, big) as f32).max(2.0) } else { 0.0 };
            if w > 0.0 {
                g.round(r(a.x + NAME, y + 5.0, w, row - 10.0), 4.0, t.accent);
            }
            let mut label = format!("{}   {}", self.metric_text(v), format_percent(ratio(v, all)));
            if metric != Metric::Files {
                label += &format!("   {} files", format_count(sum.files));
            }
            g.text(&label, r(a.x + NAME + w + 8.0, y, 230.0, row), t.muted, Font::Small, Align::Left);
            y += row;
        }
    }

    // ---- History -------------------------------------------------------------------------------

    fn paint_history(&mut self, g: &mut Canvas, a: R, s: &Store) {
        let t = self.theme;
        let points = self.history.clone();
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return self.paint_empty(g, a, Icon::History, "No history yet", "Every finished scan of this folder adds a point here.");
        };
        let plot = r(a.x + 86.0, a.y + 20.0, a.w - 112.0, (a.h * 0.45).min(220.0));
        let sizes = || points.iter().map(|p| p.size as f64);
        let (low, high) = (sizes().fold(f64::MAX, f64::min), sizes().fold(0.0, f64::max));
        let pad = ((high - low) * 0.15).max(high * 0.01 + 1.0);
        let (y0, y1) = ((low - pad).max(0.0), high + pad);
        for i in 0..=4 {
            let part = f64::from(i) / 4.0;
            let y = plot.bottom() - plot.h * part as f32;
            g.fill(r(plot.x, y, plot.w, 1.0), t.grid);
            let label = self.size_text((y0 + (y1 - y0) * part) as u64);
            g.text(&label, r(a.x + 4.0, y - 9.0, 74.0, 18.0), t.muted, Font::Small, Align::Right);
        }
        let span = f64::from(last.when - first.when).max(1.0);
        let place = |p: &crate::core::history::Point| {
            let x = if points.len() == 1 { 0.5 } else { f64::from(p.when - first.when) / span };
            (plot.x + plot.w * x as f32, plot.bottom() - plot.h * ((p.size as f64 - y0) / (y1 - y0)) as f32)
        };
        let dots: Vec<_> = points.iter().map(place).collect();
        g.polyline(&dots, 2.0, t.accent);
        let near = plot.inset(-10.0, -10.0);
        let mouse = self.mouse.filter(|(x, y)| near.has(*x, *y));
        let distance = |i: &usize| (dots[*i].0 - mouse.map_or(0.0, |m| m.0)).abs();
        let closest = mouse.and_then(|_| (0..dots.len()).min_by(|i, k| distance(i).total_cmp(&distance(k))));
        if let Some(i) = closest {
            g.fill(r(dots[i].0, plot.y, 1.0, plot.h), with_alpha(t.muted, 0.6));
        }
        for (i, (x, y)) in dots.iter().enumerate().filter(|(i, _)| points.len() <= 60 || closest == Some(*i)) {
            let rad = if closest == Some(i) { 5.0 } else { 4.0 };
            g.disc(*x, *y, rad + 1.5, t.panel);
            g.disc(*x, *y, rad, t.accent);
        }
        let tip = closest.map_or(String::new(), |i| {
            let p = &points[i];
            format!("{}\n{} in {} files", format_date(p.when, true), self.size_text(p.size), format_count(p.files))
        });
        self.hot(near, Id::HistoryPlot(closest), tip);
        g.text(&format_date(first.when, false), r(plot.x, plot.bottom() + 4.0, 120.0, 18.0), t.muted, Font::Small, Align::Left);
        if points.len() > 1 {
            let at = r(plot.right() - 120.0, plot.bottom() + 4.0, 120.0, 18.0);
            g.text(&format_date(last.when, false), at, t.muted, Font::Small, Align::Right);
        }
        self.paint_table(g, r(a.x, plot.bottom() + 30.0, a.w, a.bottom() - plot.bottom() - 30.0), s);
    }

    // ---- Lists ---------------------------------------------------------------------------------

    fn paint_table(&mut self, g: &mut Canvas, a: R, s: &Store) {
        let t = self.theme;
        let mut cols = self.columns();
        if cols.is_empty() || a.h < 60.0 {
            return;
        }
        let checks = self.view == View::Dupes;
        let lead = if checks { 34.0 } else { 8.0 };
        // Columns are dropped from the right end when the space is narrow.
        let need = |cols: &[super::model::Column]| cols.iter().map(|c| if c.width == 0.0 { 130.0 } else { c.width }).sum::<f32>();
        while need(&cols) + lead + 14.0 > a.w {
            let Some(i) = cols.iter().rposition(|c| c.width > 0.0) else { break };
            cols.remove(i);
        }
        let fixed: f32 = cols.iter().map(|c| c.width).sum();
        let flexible = cols.iter().filter(|c| c.width == 0.0).count().max(1) as f32;
        let each = (a.w - fixed - lead - 14.0) / flexible;
        cols.iter_mut().filter(|c| c.width == 0.0).for_each(|c| c.width = each);

        let sortable = !matches!(self.view, View::Dupes | View::History);
        let (by, down) = self.sort[&self.view];
        let mut x = a.x + lead;
        for c in &cols {
            let h = r(x, a.y + 1.0, c.width, HEAD_H - 2.0);
            self.column_head(g, h, Id::TableHead(c.col), c.title, c.right, (sortable && by == c.col).then_some(down));
            if sortable {
                self.hot(h, Id::TableHead(c.col), "");
            }
            x += c.width;
        }
        g.fill(r(a.x, a.y + HEAD_H, a.w, 1.0), t.border);

        let body = r(a.x, a.y + HEAD_H + 1.0, a.w, a.h - HEAD_H - 3.0);
        self.table_body = body;
        self.table_scroll.set_view(body.h);
        let first = (self.table_scroll.pos / ROW_H) as usize;
        let last = (first + (body.h / ROW_H) as usize + 2).min(self.lines.len());
        g.clip(body);
        for i in first..last {
            let l = self.lines[i];
            let line = r(body.x + 4.0, body.y - self.table_scroll.pos + i as f32 * ROW_H, body.w - 14.0, ROW_H);
            if l.header {
                g.fill(r(body.x, line.y + 1.0, body.w, ROW_H - 1.0), t.band);
                let text = self.cell(s, &l, cols[0].col).text;
                g.text(&text, line.inset(8.0, 0.0), t.text, Font::Semi, Align::Left);
                continue;
            }
            let on = self.picked.contains(&i);
            if on {
                g.round(line.inset(0.0, 1.0), 5.0, if self.tree_focus { mix(t.selection, t.panel, 0.35) } else { t.selection });
            } else if self.is_hot(Id::TableRow(i)) || self.is_hot(Id::TableCheck(i)) {
                g.round(line.inset(0.0, 1.0), 5.0, t.hover);
            }
            if self.focus_line == Some(i) && !self.tree_focus {
                g.outline(line.inset(0.0, 1.0), 5.0, with_alpha(t.accent, 0.8), 1.0);
            }
            self.hot(line, Id::TableRow(i), "");
            if checks {
                let b = r(line.x + 8.0, line.y + 5.0, 16.0, 16.0);
                if on {
                    g.round(b, 4.0, t.accent);
                    g.icon(Icon::Check, b, t.accent_text, SMALL_ICON);
                } else {
                    g.outline(b, 4.0, t.muted, 1.0);
                }
                self.hot(r(line.x, line.y, 30.0, ROW_H), Id::TableCheck(i), "");
            }
            let mut x = a.x + lead;
            for (k, c) in cols.iter().enumerate() {
                let cell = self.cell(s, &l, c.col);
                let mut q = r(x + 8.0, line.y, c.width - 16.0, ROW_H);
                let picture = match self.view {
                    _ if k > 0 => None,
                    View::Types => Some(Picture::File(self.breakdown.types[l.index].category)),
                    _ if l.node != NONE => Some(Picture::of(s, l.node)),
                    _ => None,
                };
                if let Some(p) = picture {
                    self.picture(g, &p, q.x, line.y + 5.0, 16.0);
                    (q.x, q.w) = (q.x + 23.0, q.w - 23.0);
                }
                if c.col == Col::Kind {
                    let color = t.category[self.breakdown.types[l.index].category as usize];
                    g.round(r(q.x, line.y + 8.0, 10.0, 10.0), 3.0, color);
                    (q.x, q.w) = (q.x + 16.0, q.w - 16.0);
                }
                if let Some(share) = cell.share {
                    let area = r(x + 8.0, line.y + 6.0, c.width - 70.0, ROW_H - 12.0);
                    self.bar_fill(g, area, share, with_alpha(t.bar, if t.dark { 0.75 } else { 0.9 }));
                }
                let normal = if k == 0 || sortable && by == c.col { t.text } else { t.muted };
                let ink = self.change_ink(cell.change, normal);
                g.text(&cell.text, q, ink, Font::Body, if c.right { Align::Right } else { Align::Left });
                x += c.width;
            }
        }
        g.unclip();
        self.table_track = r(body.right() - 11.0, body.y + 2.0, 11.0, body.h - 2.0);
        self.scrollbar(g, self.table_track, Id::TableBar);
    }
}
