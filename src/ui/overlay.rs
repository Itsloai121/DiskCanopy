//! Menus and dialogs that lie over the window.
use super::actions::Action;
use super::app::{App, Id};
use super::canvas::{Align, Canvas, R, r};
use super::edit::Edit;
use super::icons::Icon;
use super::text::Font;
use super::theme::with_alpha;

pub enum Overlay {
    Menu(Menu),
    Dialog(Dialog),
}

pub struct Menu {
    pub at: (f32, f32),
    pub items: Vec<MenuItem>,
    /// Chosen with the arrow keys.
    pub focus: Option<usize>,
}

pub struct MenuItem {
    pub label: String,
    /// Shown at the right: a shortcut or a size.
    pub hint: String,
    pub checked: bool,
    pub enabled: bool,
    /// None = a dividing line.
    pub action: Option<Action>,
}

impl Menu {
    pub fn new(at: (f32, f32)) -> Self {
        Menu { at, items: Vec::new(), focus: None }
    }
    pub fn add(&mut self, label: impl Into<String>, action: Action) -> &mut MenuItem {
        self.items.push(MenuItem { label: label.into(), hint: String::new(), checked: false, enabled: true, action: Some(action) });
        self.items.last_mut().expect("just added")
    }
    pub fn gap(&mut self) {
        if self.items.last().is_some_and(|i| i.action.is_some()) {
            self.items.push(MenuItem { label: String::new(), hint: String::new(), checked: false, enabled: false, action: None });
        }
    }
    /// The next item that can be chosen.
    pub fn step(&mut self, down: bool) {
        let n = self.items.len();
        let start = self.focus.unwrap_or(if down { n - 1 } else { 0 });
        let order = (1..=n).map(|k| if down { (start + k) % n } else { (start + n - k) % n });
        self.focus = order.into_iter().find(|i| self.items[*i].enabled).or(self.focus);
    }
}

impl MenuItem {
    pub fn hint(&mut self, hint: impl Into<String>) -> &mut Self {
        self.hint = hint.into();
        self
    }
    pub fn check(&mut self, on: bool) -> &mut Self {
        self.checked = on;
        self
    }
    pub fn enable(&mut self, on: bool) -> &mut Self {
        self.enabled = on;
        self
    }
}

pub struct Dialog {
    pub title: String,
    pub body: Vec<String>,
    /// Two columns, used for the list of shortcuts.
    pub pairs: Vec<(String, &'static str)>,
    /// The names to skip while scanning, and the box to add one.
    pub list: Option<(Vec<String>, Edit)>,
    /// None closes the dialog.
    pub buttons: Vec<(String, Option<Action>)>,
    /// The button that Enter presses.
    pub focus: usize,
    /// The first button destroys something.
    pub danger: bool,
}

impl Dialog {
    pub fn new(title: impl Into<String>) -> Self {
        Dialog { title: title.into(), body: Vec::new(), pairs: Vec::new(), list: None, buttons: Vec::new(), focus: 0, danger: false }
    }
}

const ITEM_H: f32 = 28.0;
const GAP_H: f32 = 9.0;
const LIST_ROWS: usize = 8;

impl App {
    pub fn paint_overlay(&mut self, g: &mut Canvas) {
        let Some(overlay) = self.overlay.take() else { return };
        let (w, h) = g.size();
        // What lies below cannot be clicked.
        self.hot(r(0.0, 0.0, w, h), Id::Shade, "");
        let overlay = match overlay {
            Overlay::Menu(m) => {
                self.paint_menu(g, &m, w, h);
                Overlay::Menu(m)
            }
            Overlay::Dialog(mut d) => {
                g.fill(r(0.0, 0.0, w, h), with_alpha(0, 0.45));
                self.paint_dialog(g, &mut d, w, h);
                Overlay::Dialog(d)
            }
        };
        self.overlay = Some(overlay);
    }

    fn paint_menu(&mut self, g: &mut Canvas, m: &Menu, w: f32, h: f32) {
        let t = self.theme;
        let text = m.items.iter().map(|i| {
            let hint = if i.hint.is_empty() { 0.0 } else { g.width_of(&i.hint, Font::Small) + 28.0 };
            g.width_of(&i.label, Font::Body) + hint
        });
        let mw = (text.fold(120.0, f32::max) + 52.0).min(w - 12.0);
        let mh = m.items.iter().map(|i| if i.action.is_some() { ITEM_H } else { GAP_H }).sum::<f32>() + 10.0;
        let x = m.at.0.min(w - mw - 6.0).max(6.0);
        let below = m.at.1 + mh <= h - 6.0;
        let y = if below { m.at.1 } else { (m.at.1 - mh).max(6.0).min((h - mh - 6.0).max(6.0)) };
        let area = r(x, y, mw, mh);
        shadow(g, area, 8.0);
        g.round(area, 8.0, t.raised);
        g.outline(area, 8.0, t.border, 1.0);
        self.hot(area, Id::Inert, "");
        let mut y = y + 5.0;
        for (i, item) in m.items.iter().enumerate() {
            if item.action.is_none() {
                g.fill(r(x + 10.0, y + GAP_H / 2.0, mw - 20.0, 1.0), t.border);
                y += GAP_H;
                continue;
            }
            let line = r(x + 4.0, y, mw - 8.0, ITEM_H);
            if item.enabled && (self.is_hot(Id::MenuItem(i)) || m.focus == Some(i)) {
                g.round(line, 5.0, t.selection);
            }
            let ink = if item.enabled { t.text } else { with_alpha(t.muted, 0.6) };
            if item.checked {
                g.icon(Icon::Check, r(line.x + 6.0, y, 18.0, ITEM_H), t.accent, 11.0);
            }
            let hint = if item.hint.is_empty() { 0.0 } else { g.width_of(&item.hint, Font::Small) + 4.0 };
            g.text(&item.label, r(line.x + 30.0, y, line.w - 42.0 - hint, ITEM_H), ink, Font::Body, Align::Left);
            g.text(
                &item.hint,
                r(line.x, y, line.w - 10.0, ITEM_H),
                with_alpha(t.muted, if item.enabled { 1.0 } else { 0.6 }),
                Font::Small,
                Align::Right,
            );
            if item.enabled {
                self.hot(line, Id::MenuItem(i), "");
            }
            y += ITEM_H;
        }
    }

    fn paint_dialog(&mut self, g: &mut Canvas, d: &mut Dialog, w: f32, h: f32) {
        const LINE: f32 = 19.0;
        const PAD: f32 = 24.0;
        let t = self.theme;
        let dw = 480.0f32.min(w - 24.0);
        let inner = dw - 2.0 * PAD;
        // Long paths are wrapped, never cut: the user must see exactly what is meant.
        let title = g.fonts.wrap(&d.title, Font::Title, inner);
        let body: Vec<String> = d.body.iter().flat_map(|p| g.fonts.wrap(p, Font::Body, inner)).collect();
        let half = d.pairs.len().div_ceil(2);
        let mut dh = PAD + title.len() as f32 * 24.0 + 8.0 + body.len() as f32 * LINE + half as f32 * 21.0 + 20.0 + 34.0 + PAD - 6.0;
        if !d.pairs.is_empty() {
            dh += 12.0;
        }
        if d.list.is_some() {
            dh += LIST_ROWS as f32 * ROW + 60.0;
        }
        const ROW: f32 = 26.0;
        let area = r(((w - dw) / 2.0).round(), ((h - dh) / 2.0).max(6.0).round(), dw, dh.min(h - 12.0));
        shadow(g, area, 12.0);
        g.round(area, 12.0, t.panel);
        g.outline(area, 12.0, t.border, 1.0);
        self.hot(area, Id::Inert, "");
        let buttons_y = area.bottom() - PAD - 28.0;
        let x = area.x + PAD;
        let mut y = area.y + PAD - 4.0;
        for line in &title {
            g.text(line, r(x, y, inner, 24.0), t.text, Font::Title, Align::Left);
            y += 24.0;
        }
        y += 8.0;
        for line in &body {
            if y + LINE > buttons_y {
                break;
            }
            g.text(line, r(x, y, inner, LINE), t.muted, Font::Body, Align::Left);
            y += LINE;
        }
        if !d.pairs.is_empty() {
            y += 12.0;
        }
        for (i, (key, what)) in d.pairs.iter().enumerate() {
            let col = r(x + (i / half) as f32 * (inner / 2.0 + 6.0), y + (i % half) as f32 * 21.0, inner / 2.0 - 6.0, 21.0);
            if col.bottom() > buttons_y {
                continue;
            }
            g.text(key, r(col.x, col.y, 92.0, col.h), t.text, Font::Semi, Align::Left);
            g.text(what, r(col.x + 94.0, col.y, col.w - 94.0, col.h), t.muted, Font::Body, Align::Left);
        }
        if let Some((names, edit)) = &mut d.list {
            y += 10.0;
            let field = r(x, y, inner - 78.0, 32.0);
            g.round(field, 7.0, t.raised);
            g.outline(field, 7.0, t.accent, 1.0);
            self.hot(field, Id::DialogField, "");
            self.caret = edit.paint(g, t, field.inset(10.0, 7.0), true, "Name or full path, for example *.tmp");
            self.dialog_button(g, r(field.right() + 8.0, y, 70.0, 32.0), usize::MAX, "Add", false, t.accent);
            y += 40.0;
            let first = names.len().saturating_sub(LIST_ROWS);
            for (i, name) in names.iter().enumerate().skip(first) {
                let line = r(x, y, inner, ROW);
                g.text(name, r(x + 10.0, y, inner - 44.0, ROW), t.text, Font::Body, Align::Left);
                let cross = r(line.right() - 28.0, y + 2.0, 24.0, 22.0);
                if self.is_hot(Id::DialogRemove(i)) {
                    g.round(cross, 5.0, t.hover);
                }
                g.icon(Icon::Close, cross, t.muted, 9.5);
                self.hot(cross, Id::DialogRemove(i), "Remove");
                y += ROW;
            }
            if names.is_empty() {
                g.text("Nothing is skipped.", r(x + 10.0, y, inner, ROW), t.muted, Font::Body, Align::Left);
            }
        }
        let mut right = area.right() - PAD;
        for (i, (label, _)) in d.buttons.iter().enumerate().rev() {
            let bw = (g.width_of(label, Font::Semi) + 32.0).max(84.0);
            let color = if d.danger { t.danger } else { t.accent };
            self.dialog_button(g, r(right - bw, buttons_y, bw, 34.0), i, label, i == 0, color);
            if d.focus == i && d.list.is_none() {
                g.outline(r(right - bw - 3.0, buttons_y - 3.0, bw + 6.0, 40.0), 9.0, with_alpha(t.text, 0.55), 1.5);
            }
            right -= bw + 10.0;
        }
    }

    fn dialog_button(&mut self, g: &mut Canvas, a: R, id: usize, label: &str, strong: bool, color: u32) {
        let t = self.theme;
        let hot = self.is_hot(Id::DialogButton(id));
        if strong {
            g.round(a, 7.0, if hot { super::theme::mix(color, t.text, 0.15) } else { color });
            g.text(label, a, super::theme::ink_on(color), Font::Semi, Align::Center);
        } else {
            g.round(a, 7.0, if hot { t.hover } else { t.raised });
            g.outline(a, 7.0, t.border, 1.0);
            g.text(label, a, t.text, Font::Body, Align::Center);
        }
        self.hot(a, Id::DialogButton(id), "");
    }
}

fn shadow(g: &mut Canvas, a: R, radius: f32) {
    for i in 1..=4 {
        let d = i as f32 * 1.5;
        g.round(r(a.x - d, a.y - d + 3.0, a.w + 2.0 * d, a.h + 2.0 * d), radius + d, 0x0E00_0000);
    }
}
