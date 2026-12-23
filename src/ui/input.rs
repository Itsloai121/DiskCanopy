//! Mouse and keyboard.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::core::store::NONE;
use crate::core::text::lower;

use super::actions::{Action, Removal};
use super::app::*;
use super::canvas::{Canvas, R};
use super::edit::{Edit, Move};
use super::overlay::Overlay;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Space,
    F1,
    F5,
    F10,
    Menu,
    Back,
    /// A letter or digit pressed together with Ctrl, in lower case.
    Char(char),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Mods {
    /// Ctrl, or Cmd on a Mac.
    pub command: bool,
    pub shift: bool,
    /// Alt, or Option on a Mac.
    pub alt: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    Once,
    Twice,
    Right,
}

const SEARCH_DELAY: Duration = Duration::from_millis(220);
const MAC: bool = cfg!(target_os = "macos");

impl App {
    fn hot_at(&self, x: f32, y: f32) -> Option<&Hot> {
        self.hots.iter().rev().find(|h| h.r.has(x, y))
    }

    pub fn hot(&mut self, r: R, id: Id, tip: impl Into<String>) {
        self.hots.push(Hot { r, id, tip: tip.into() });
    }

    pub fn mouse_leave(&mut self) {
        self.mouse = None;
        self.hover = None;
        self.redraw();
    }

    pub fn mouse_move(&mut self, g: &Canvas, x: f32, y: f32) {
        self.mouse = Some((x, y));
        match self.drag {
            Some(Id::Splitter) => {
                self.settings.split = ((x - 8.0) / (g.size().0 - 16.0)).clamp(0.18, 0.80);
                return self.redraw();
            }
            Some(id @ (Id::TreeBar | Id::TableBar)) => {
                let offset = self.drag_offset;
                let (bar, track) = self.bar(id);
                let room = (track.h - bar.thumb(track).h).max(1.0);
                bar.jump((y - offset - track.y) / room * bar.limit());
                return self.redraw();
            }
            Some(Id::Search | Id::DialogField) => {
                if let Some((edit, area)) = self.focused_edit() {
                    edit.click(x - area.x, true);
                }
                return self.redraw();
            }
            _ => {}
        }
        let hot = self.hot_at(x, y).cloned();
        let id = hot.as_ref().map(|h| h.id);
        if id != self.hover.as_ref().map(|h| h.id) {
            if let (Some(Id::MenuItem(_)), Some(Overlay::Menu(m))) = (id, &mut self.overlay) {
                m.focus = None;
            }
            self.hover_since = Instant::now();
            self.hover = hot;
            self.redraw();
        } else if matches!(id, Some(Id::Map | Id::HistoryPlot(_))) || self.view == View::Chart && self.overlay.is_none() {
            self.hover = hot;
            self.redraw(); // follows the pointer
        }
    }

    fn bar(&mut self, id: Id) -> (&mut Scroller, R) {
        if id == Id::TreeBar { (&mut self.tree_scroll, self.tree_track) } else { (&mut self.table_scroll, self.table_track) }
    }

    /// `lines` is positive when the content should move down.
    pub fn wheel(&mut self, x: f32, y: f32, lines: f32) {
        if self.overlay.is_some() {
            return;
        }
        if self.tree_body.has(x, y) {
            self.tree_scroll.by(-lines * ROW_H);
        } else if self.table_body.has(x, y) {
            self.table_scroll.by(-lines * ROW_H);
        }
        self.redraw();
    }

    pub fn release(&mut self) {
        if self.drag.take().is_some() {
            self.redraw();
        }
    }

    fn map_item(&self, x: f32, y: f32) -> Option<u32> {
        let (map, a) = (self.map.map.as_ref()?, self.map.area);
        map.hit((x - a.x) * map.width as f32 / a.w, (y - a.y) * map.height as f32 / a.h).map(|i| i.node)
    }

    pub fn press(&mut self, x: f32, y: f32, how: Press) {
        self.mouse = Some((x, y));
        self.hover_since = Instant::now();
        self.redraw();
        let Some(Hot { r: area, id, .. }) = self.hot_at(x, y).cloned() else {
            self.search_focus = false;
            return;
        };
        if self.overlay.is_some() {
            return self.press_overlay(id, area, x);
        }
        self.search_focus = id == Id::Search;
        let sel_scan = self.sel.map(|s| s.scan);
        if how == Press::Right {
            return self.right_click(id, x, y);
        }
        let twice = how == Press::Twice;
        match id {
            Id::Splitter => self.drag = Some(id),
            Id::TreeBar | Id::TableBar => {
                self.drag = Some(id);
                let (bar, track) = self.bar(id);
                let thumb = bar.thumb(track);
                self.drag_offset = if y >= thumb.y && y < thumb.bottom() { y - thumb.y } else { thumb.h / 2.0 };
                let room = (track.h - thumb.h).max(1.0);
                let offset = self.drag_offset;
                let (bar, track) = self.bar(id);
                bar.jump((y - offset - track.y) / room * bar.limit());
            }
            Id::Search => {
                self.drag = Some(id);
                self.search.click(x - self.search_rect.x, self.mods.shift);
                if twice {
                    self.drag = None;
                    self.search.select_all();
                }
            }
            Id::TreeChevron(i) => {
                self.tree_focus = true;
                self.toggle(i, None);
            }
            Id::TreeRow(i) => {
                self.tree_focus = true;
                let Some(row) = self.rows.get(i).copied() else { return };
                if row.group || twice && row.can_open {
                    self.toggle(i, None);
                } else if twice && !self.is_dir(row.at) {
                    self.open_item(row.at);
                } else {
                    self.select(row.at);
                }
            }
            Id::TableCheck(i) => {
                self.tree_focus = false;
                self.flip(i);
                self.focus_line = Some(i);
                self.anchor_line = Some(i);
            }
            Id::TableRow(i) => self.click_line(i, twice),
            Id::Map => {
                self.tree_focus = false;
                let (Some(node), Some(scan)) = (self.map_item(x, y), sel_scan) else { return };
                if !twice {
                    self.map.pick = Some(node);
                    return;
                }
                // One level down, towards the item.
                let (Some(tree), Some(root)) = (self.scan_of(scan), self.map.map.as_ref().map(|m| m.root)) else { return };
                let s = tree.store();
                let child = s.up(node).find(|n| s.parent(*n) == root).unwrap_or(node);
                if s.is_dir(child) { self.go_to(Ref { scan, node: child }) } else { self.open_item(Ref { scan, node }) }
            }
            Id::ChartItem(i) => {
                if let (Some(node), Some(scan)) = (self.chart.shown.get(i).copied().filter(|n| *n != NONE), sel_scan)
                    && self.is_dir(Ref { scan, node })
                {
                    self.go_to(Ref { scan, node });
                }
            }
            _ => self.command(id, (area.x, area.bottom() + 3.0)),
        }
    }

    fn is_dir(&self, at: Ref) -> bool {
        self.entry(at.scan).is_some_and(|e| e.scan.store().is_dir(at.node))
    }

    fn flip(&mut self, line: usize) {
        if !self.picked.remove(&line) {
            self.picked.insert(line);
        }
    }

    fn click_line(&mut self, i: usize, twice: bool) {
        self.tree_focus = false;
        if i >= self.lines.len() {
            return;
        }
        match self.anchor_line {
            Some(anchor) if self.mods.shift => {
                if !self.mods.command {
                    self.picked.clear();
                }
                let range = anchor.min(i)..=anchor.max(i);
                self.picked.extend(range.filter(|k| self.lines.get(*k).is_some_and(|l| !l.header)));
            }
            _ => {
                if self.mods.command {
                    self.flip(i);
                } else if self.view != View::Dupes {
                    // Ticked duplicates survive a click meant only to look at one of them.
                    self.picked = [i].into();
                }
                self.anchor_line = Some(i);
            }
        }
        self.focus_line = Some(i);
        if twice {
            self.key(Key::Enter);
        }
    }

    fn right_click(&mut self, id: Id, x: f32, y: f32) {
        let at = (x, y);
        let Some(scan) = self.sel.map(|s| s.scan) else { return };
        match id {
            Id::TreeRow(i) | Id::TreeChevron(i) => {
                self.tree_focus = true;
                let Some(row) = self.rows.get(i).copied() else { return };
                self.select(row.at);
                self.item_menu(vec![row.at.node], row.at.scan, at);
            }
            Id::TableRow(i) | Id::TableCheck(i) => {
                self.tree_focus = false;
                let Some(line) = self.lines.get(i).copied().filter(|l| l.node != NONE) else { return };
                self.focus_line = Some(i);
                if self.view == View::Dupes && !self.picked.contains(&i) {
                    return self.item_menu(vec![line.node], scan, at);
                }
                if !self.picked.contains(&i) {
                    self.picked = [i].into();
                    self.anchor_line = Some(i);
                }
                self.item_menu(self.picked_nodes(), scan, at);
            }
            Id::Map => {
                if let Some(node) = self.map_item(x, y) {
                    self.map.pick = Some(node);
                    self.item_menu(vec![node], self.map.scan, at);
                }
            }
            Id::ChartItem(i) => {
                if let Some(node) = self.chart.shown.get(i).copied().filter(|n| *n != NONE) {
                    self.item_menu(vec![node], scan, at);
                }
            }
            _ => {}
        }
    }

    // ---- Menus and dialogs ---------------------------------------------------------------------

    fn press_overlay(&mut self, id: Id, area: R, x: f32) {
        match (id, &mut self.overlay) {
            (Id::MenuItem(i), Some(Overlay::Menu(m))) => {
                let action = m.items[i].action.take();
                self.close_overlay();
                action.into_iter().for_each(|a| self.act(a));
            }
            (Id::DialogButton(i), Some(Overlay::Dialog(d))) => {
                if i == usize::MAX {
                    return self.add_exclude();
                }
                let action = d.buttons[i].1.take();
                self.close_overlay();
                action.into_iter().for_each(|a| self.act(a));
            }
            (Id::DialogRemove(i), Some(Overlay::Dialog(d))) => {
                if let Some((names, _)) = &mut d.list {
                    names.remove(i);
                    self.settings.excludes = names.clone();
                    self.save_settings();
                }
            }
            (Id::DialogField, Some(Overlay::Dialog(d))) => {
                if let Some((_, edit)) = &mut d.list {
                    edit.click(x - area.x - 10.0, self.mods.shift);
                    self.drag = Some(id);
                }
            }
            (Id::Shade, Some(Overlay::Menu(_))) => self.close_overlay(),
            _ => {}
        }
    }

    pub fn close_overlay(&mut self) {
        let was_list = matches!(&self.overlay, Some(Overlay::Dialog(d)) if d.list.is_some());
        if was_list {
            self.add_exclude();
        }
        self.overlay = None;
        self.hover = None;
        self.redraw();
    }

    fn add_exclude(&mut self) {
        let Some(Overlay::Dialog(d)) = &mut self.overlay else { return };
        let Some((names, edit)) = &mut d.list else { return };
        let new = crate::core::text::split_list(&edit.text, ';');
        edit.set("");
        if new.is_empty() {
            return;
        }
        for n in new {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        self.settings.excludes = names.clone();
        self.save_settings();
        self.toast("Saved. Scan again (F5) to apply it.");
    }

    fn overlay_key(&mut self, key: Key) {
        self.redraw();
        let pressed = match self.overlay.as_mut() {
            Some(Overlay::Menu(m)) => match key {
                Key::Up | Key::Down => {
                    m.step(key == Key::Down);
                    return;
                }
                Key::Enter | Key::Space => m.focus.map(Id::MenuItem),
                Key::Esc | Key::Left | Key::Tab => return self.close_overlay(),
                _ => None,
            },
            Some(Overlay::Dialog(d)) => match key {
                Key::Enter if d.list.is_some() => Some(Id::DialogButton(usize::MAX)),
                Key::Enter | Key::Space => Some(Id::DialogButton(d.focus)),
                Key::Esc => return self.close_overlay(),
                Key::Tab | Key::Left | Key::Right => {
                    d.focus = (d.focus + 1) % d.buttons.len().max(1);
                    return;
                }
                _ => None,
            },
            None => None,
        };
        if let Some(id) = pressed {
            self.press_overlay(id, R::default(), 0.0);
        }
    }

    // ---- Text boxes ----------------------------------------------------------------------------

    /// The text box that gets what is typed, and where it is.
    pub fn focused_edit(&mut self) -> Option<(&mut Edit, R)> {
        match &mut self.overlay {
            Some(Overlay::Dialog(d)) => {
                let field = self.hots.iter().find(|h| h.id == Id::DialogField).map(|h| h.r.inset(10.0, 7.0));
                d.list.as_mut().map(|(_, e)| (e, field.unwrap_or_default()))
            }
            Some(Overlay::Menu(_)) => None,
            None if self.search_focus && !self.scans.is_empty() => Some((&mut self.search, self.search_rect)),
            None => None,
        }
    }

    fn typed_into_edit(&mut self) {
        if self.overlay.is_none() {
            self.search_due = Some(Instant::now() + SEARCH_DELAY);
        }
        self.redraw();
    }

    /// Returns false when the key means something else.
    fn edit_key(&mut self, key: Key) -> bool {
        let Mods { command, shift, alt } = self.mods;
        let word = if MAC { alt } else { command };
        let line = MAC && command;
        let clip = matches!(key, Key::Char('v')) && command;
        let pasted = if clip { self.host.paste() } else { None };
        let Some((e, _)) = self.focused_edit() else { return false };
        let mut changed = false;
        let mut copied = None;
        match key {
            Key::Left if line => e.go(Move::Home, shift),
            Key::Right if line => e.go(Move::End, shift),
            Key::Left => e.go(if word { Move::WordLeft } else { Move::Left }, shift),
            Key::Right => e.go(if word { Move::WordRight } else { Move::Right }, shift),
            Key::Home => e.go(Move::Home, shift),
            Key::End => e.go(Move::End, shift),
            Key::Backspace | Key::Delete => {
                e.delete(key == Key::Delete, word);
                changed = true;
            }
            Key::Char('a') if command => e.select_all(),
            Key::Char('c' | 'x') if command => {
                copied = Some(e.selected().to_owned()).filter(|t| !t.is_empty());
                if key == Key::Char('x') && copied.is_some() {
                    e.insert("");
                    changed = true;
                }
            }
            Key::Char('v') if command => {
                e.insert(&pasted.unwrap_or_default());
                changed = true;
            }
            Key::Space => {}
            _ => return false,
        }
        if let Some(Err(e)) = copied.map(|t| self.host.copy(t)) {
            self.error(e);
        }
        if changed {
            self.typed_into_edit();
        }
        self.redraw();
        true
    }

    /// Text from the keyboard or an input method.
    pub fn text(&mut self, text: &str) {
        if self.mods.command || text.chars().all(char::is_control) {
            return;
        }
        if let Some((e, _)) = self.focused_edit() {
            e.insert(text);
            return self.typed_into_edit();
        }
        if self.overlay.is_none() && self.tree_focus {
            self.jump_to_name(text);
        }
    }

    pub fn preedit(&mut self, text: &str) {
        if let Some((e, _)) = self.focused_edit() {
            e.set_preedit(text);
            self.redraw();
        }
    }

    /// Typing the start of a name jumps to it.
    fn jump_to_name(&mut self, text: &str) {
        let now = Instant::now();
        if now - self.typed.1 > Duration::from_millis(900) {
            self.typed.0.clear();
        }
        self.typed.0 += &lower(text);
        self.typed.1 = now;
        if self.typed.0.trim().is_empty() || self.rows.is_empty() {
            return;
        }
        let n = self.rows.len();
        let from = self.sel.and_then(|s| self.row_of(s)).unwrap_or(0);
        let skip = usize::from(self.typed.0.chars().count() == 1);
        let fits = |i: &usize| {
            let row = &self.rows[*i];
            !row.group && self.entry(row.at.scan).is_some_and(|e| lower(&e.scan.store().show_name(row.at.node)).starts_with(&self.typed.0))
        };
        if let Some(i) = (skip..=n).map(|k| (from + k) % n).find(fits) {
            self.select(self.rows[i].at);
        }
    }

    // ---- Keys ----------------------------------------------------------------------------------

    /// Returns whether the key did something.
    pub fn key(&mut self, key: Key) -> bool {
        let Mods { command, shift, alt } = self.mods;
        self.redraw();
        if self.overlay.is_some() {
            if !self.edit_key(key) {
                self.overlay_key(key);
            }
            return true;
        }
        if alt && !self.search_focus {
            match key {
                Key::Enter if cfg!(windows) => {
                    let saved = self.current().is_some_and(|e| e.saved);
                    if let Some(p) = self.sel.filter(|_| !saved).and_then(|s| self.path_of(s)) {
                        self.act(Action::Properties(p));
                    }
                    return true;
                }
                Key::Left => return self.key_without_mods(Key::Back),
                Key::Up => return self.key_without_mods(Key::Backspace),
                _ => {}
            }
        }
        if command {
            match key {
                Key::Char('f') => {
                    self.search_focus = !self.scans.is_empty();
                    self.search.select_all();
                    return true;
                }
                Key::Char('o') => {
                    self.act(Action::PickFolder);
                    return true;
                }
                Key::Char('e') => {
                    self.act(Action::ExportFolders { files: false });
                    return true;
                }
                Key::Char('s') => {
                    self.act(Action::SaveScan);
                    return true;
                }
                Key::Char(c @ '0'..='9') if !self.scans.is_empty() => {
                    let i = (c as usize + 9 - '0' as usize) % 10; // 0 is the tenth
                    self.set_view(View::ALL[i]);
                    return true;
                }
                _ => {}
            }
        }
        let current = self.current().map(|e| (e.id, e.scan.running()));
        match key {
            Key::F1 => self.act(Action::About),
            Key::F5 | Key::Char('r') => {
                if let (Some((scan, _)), Some(sel)) = (current, self.sel) {
                    self.refresh(if shift { sel } else { Ref { scan, node: 0 } });
                }
            }
            Key::Esc => {
                if self.search_focus && !self.search.text.is_empty() {
                    self.search.set("");
                    self.run_search();
                } else if let Some(scan) = self.current_scan().filter(|s| s.running()) {
                    scan.cancel();
                }
                self.search_focus = false;
            }
            Key::Tab => {
                self.search_focus = false;
                self.tree_focus = !self.tree_focus;
                if !self.tree_focus && self.focus_line.is_none() && !self.lines.is_empty() {
                    self.focus_first_line();
                }
            }
            Key::Back => {
                while let Some(r) = self.back.pop() {
                    if self.entry(r.scan).is_some_and(|e| !e.scan.store().removed(r.node)) {
                        self.select_with(r, true, false);
                        break;
                    }
                }
            }
            Key::Enter | Key::Down if self.search_focus => {
                if key == Key::Enter {
                    self.run_search();
                }
                self.search_focus = false;
                self.tree_focus = false;
                self.focus_first_line();
            }
            _ if self.search_focus => return self.edit_key(key),
            Key::Char('c') if command => {
                let picked = if self.tree_focus { Vec::new() } else { self.picked_nodes() };
                let Some(sel) = self.sel else { return true };
                let nodes = if picked.is_empty() { vec![sel.node] } else { picked };
                let paths = nodes.iter().filter_map(|n| self.path_of(Ref { scan: sel.scan, node: *n })).collect();
                self.act(Action::Copy(paths));
            }
            Key::Char('a') if command => {
                if !self.tree_focus && self.view != View::Dupes {
                    self.picked = (0..self.lines.len()).filter(|i| self.lines[*i].node != NONE).collect();
                }
            }
            // The key that Mac keyboards call "delete".
            Key::Backspace if MAC && command => return self.key_without_mods(Key::Delete),
            Key::Backspace => {
                if let (Some(sel), Some(e)) = (self.sel, self.current()) {
                    let up = e.scan.store().parent(sel.node);
                    if up != NONE {
                        self.go_to(Ref { node: up, ..sel });
                    }
                }
            }
            _ if current.is_none() => return false,
            _ if self.tree_focus => return self.tree_key_press(key),
            _ if self.view == View::Map => return self.map_key(key),
            _ => return self.line_key(key),
        }
        true
    }

    fn key_without_mods(&mut self, key: Key) -> bool {
        let mods = std::mem::take(&mut self.mods);
        self.mods.shift = mods.shift;
        let done = self.key(key);
        self.mods = mods;
        done
    }

    fn focus_first_line(&mut self) {
        let first = self.lines.iter().position(|l| !l.header);
        self.focus_line = first;
        self.anchor_line = first;
        if self.view != View::Dupes {
            self.picked = first.into_iter().collect();
        }
    }

    fn page(bar: &Scroller) -> isize {
        ((bar.view / ROW_H) as isize - 1).max(1)
    }

    fn tree_key_press(&mut self, key: Key) -> bool {
        let Some(sel) = self.sel else { return false };
        let at = self.row_of(sel);
        let page = Self::page(&self.tree_scroll);
        let now = at.unwrap_or(0) as isize;
        let row = at.map(|i| self.rows[i]);
        let step = match key {
            Key::Up => now - 1,
            Key::Down => now + 1,
            Key::PageUp => now - page,
            Key::PageDown => now + page,
            Key::Home => 0,
            Key::End => self.rows.len() as isize - 1,
            Key::Right => {
                match (at, row) {
                    (Some(i), Some(r)) if r.can_open && !r.open => self.toggle(i, Some(true)),
                    (_, Some(r)) if r.open => return self.tree_key_press(Key::Down),
                    _ => {}
                }
                return true;
            }
            Key::Left => {
                match (at, row) {
                    (Some(i), Some(r)) if r.open => self.toggle(i, Some(false)),
                    _ => return self.key_without_mods(Key::Backspace),
                }
                return true;
            }
            Key::Enter => {
                match (at, row) {
                    (Some(i), Some(r)) if r.can_open => self.toggle(i, None),
                    _ => self.open_item(sel),
                }
                return true;
            }
            Key::Delete => {
                self.act(Action::Remove(Removal { scan: sel.scan, nodes: vec![sel.node], permanent: self.mods.shift }));
                return true;
            }
            Key::Menu => return self.menu_at_row(sel, now),
            Key::F10 if self.mods.shift => return self.menu_at_row(sel, now),
            _ => return false,
        };
        // Rows that stand for a group of files are stepped over.
        let last = self.rows.len() as isize - 1;
        let to = step.clamp(0, last);
        let down = step > now;
        let real = |i: &isize| !self.rows[*i as usize].group;
        let found = if down { (to..=last).find(real).or((0..to).rev().find(real)) } else { (0..=to).rev().find(real) };
        if let Some(i) = found {
            self.select(self.rows[i as usize].at);
        }
        true
    }

    fn menu_at_row(&mut self, sel: Ref, row: isize) -> bool {
        let y = self.tree_body.y + (row + 1) as f32 * ROW_H - self.tree_scroll.pos;
        let y = y.clamp(self.tree_body.y, self.tree_body.bottom());
        self.item_menu(vec![sel.node], sel.scan, (self.tree_body.x + 60.0, y));
        true
    }

    fn map_key(&mut self, key: Key) -> bool {
        let (Some(node), Some(sel)) = (self.map.pick, self.sel) else { return false };
        let at = Ref { scan: sel.scan, node };
        match key {
            Key::Delete => self.act(Action::Remove(Removal { scan: sel.scan, nodes: vec![node], permanent: self.mods.shift })),
            Key::Enter if self.is_dir(at) => self.go_to(at),
            Key::Enter => self.open_item(at),
            _ => return false,
        }
        true
    }

    fn line_key(&mut self, key: Key) -> bool {
        if self.lines.is_empty() {
            return false;
        }
        let page = Self::page(&self.table_scroll);
        let now = self.focus_line.map_or(-1, |i| i as isize);
        let step = match key {
            Key::Up => now - 1,
            Key::Down => now + 1,
            Key::PageUp => now - page,
            Key::PageDown => now + page,
            Key::Home => 0,
            Key::End => self.lines.len() as isize - 1,
            Key::Space => {
                self.focus_line.into_iter().for_each(|i| self.flip(i));
                return true;
            }
            Key::Delete => {
                self.remove_picked(self.mods.shift);
                return true;
            }
            Key::Enter => {
                self.open_line();
                return true;
            }
            _ => return false,
        };
        let last = self.lines.len() as isize - 1;
        let to = step.clamp(0, last);
        let real = |i: &isize| !self.lines[*i as usize].header;
        let up = || (0..=to).rev().find(real);
        let down = || (to..=last).find(real);
        let Some(i) = (if step > now { down().or_else(up) } else { up().or_else(down) }) else { return true };
        let i = i as usize;
        self.focus_line = Some(i);
        if self.view != View::Dupes {
            let from = self.anchor_line.filter(|_| self.mods.shift).unwrap_or(i);
            self.anchor_line = Some(from);
            self.picked = (from.min(i)..=from.max(i)).filter(|k| !self.lines[*k].header).collect();
        }
        self.table_scroll.show(i as f32 * ROW_H, ROW_H);
        true
    }

    fn open_line(&mut self) {
        let (Some(line), Some(sel)) = (self.focus_line.and_then(|i| self.lines.get(i)).copied(), self.sel) else { return };
        if self.view == View::Types && !line.header {
            // Lists the files of this type.
            let ext = self.breakdown.types[line.index].ext.clone();
            if !ext.is_empty() {
                self.search.set(&format!("ext:{ext}"));
                self.run_search();
            }
        } else if line.node != NONE {
            let at = Ref { scan: sel.scan, node: line.node };
            if self.is_dir(at) { self.go_to(at) } else { self.open_item(at) }
        }
    }

    /// Files and folders dropped on the window.
    pub fn drop_path(&mut self, path: PathBuf) {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dcscan")) {
            self.open_saved(path);
        } else if path.is_dir() {
            self.start_scan_at(path.as_os_str());
        } else {
            self.error("Drop a folder or a saved scan here.");
        }
    }
}
