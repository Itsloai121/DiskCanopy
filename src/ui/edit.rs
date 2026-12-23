//! A one-line text box that also handles right-to-left text and the clipboard.
use unicode_segmentation::UnicodeSegmentation;

use super::canvas::{Align, Canvas, R};
use super::text::Font;
use super::theme::{Theme, with_alpha};

const MAX_LEN: usize = 2000;

#[derive(Default, Debug, Clone)]
pub struct Edit {
    pub text: String,
    /// Byte positions, always between two characters.
    caret: usize,
    anchor: usize,
    /// Unfinished text of an input method.
    preedit: String,
    scroll: f32,
    /// A click that has not been turned into a position yet; that needs the fonts.
    clicked: Option<(f32, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    Home,
    End,
}

/// Whether reading starts at the right, judged by the first letter that has a direction.
fn is_rtl(text: &str) -> bool {
    let rtl = |c: char| matches!(c, '\u{590}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}');
    text.chars().find(|c| c.is_alphabetic()).is_some_and(rtl)
}

impl Edit {
    pub fn set(&mut self, text: &str) {
        self.text = text.into();
        self.caret = text.len();
        self.anchor = text.len();
        self.preedit.clear();
    }

    fn selection(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    /// Replaces the selection. Line breaks and other control characters are left out.
    pub fn insert(&mut self, new: &str) {
        self.preedit.clear();
        let range = self.selection();
        let room = MAX_LEN.saturating_sub(self.text.len() - range.len());
        let mut clean: String = new.chars().filter(|c| !c.is_control()).collect();
        while clean.len() > room {
            clean.pop();
        }
        self.caret = range.start + clean.len();
        self.text.replace_range(range, &clean);
        self.anchor = self.caret;
    }

    pub fn set_preedit(&mut self, text: &str) {
        self.preedit = text.into();
    }

    fn step(&self, forward: bool, word: bool) -> usize {
        let at = self.caret;
        if forward {
            let rest = &self.text[at..];
            let len = if word {
                rest.split_word_bound_indices().skip(1).find(|(_, w)| !w.trim().is_empty()).map_or(rest.len(), |(i, _)| i)
            } else {
                rest.graphemes(true).next().map_or(0, str::len)
            };
            at + len
        } else {
            let before = &self.text[..at];
            if word {
                before.split_word_bound_indices().rev().find(|(_, w)| !w.trim().is_empty()).map_or(0, |(i, _)| i)
            } else {
                at - before.graphemes(true).next_back().map_or(0, str::len)
            }
        }
    }

    pub fn delete(&mut self, forward: bool, word: bool) {
        if self.selection().is_empty() {
            self.anchor = self.step(forward, word);
        }
        self.insert("");
    }

    pub fn go(&mut self, to: Move, select: bool) {
        let rtl = is_rtl(&self.text);
        let chosen = self.selection();
        self.caret = match to {
            Move::Home => 0,
            Move::End => self.text.len(),
            // Without Shift, an arrow first leaves the selection on its side.
            Move::Left | Move::Right if !select && !chosen.is_empty() => {
                if (to == Move::Right) != rtl {
                    chosen.end
                } else {
                    chosen.start
                }
            }
            Move::Left | Move::WordLeft => self.step(rtl, to == Move::WordLeft),
            Move::Right | Move::WordRight => self.step(!rtl, to == Move::WordRight),
        };
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn click(&mut self, x: f32, select: bool) {
        self.clicked = Some((x, select));
    }

    /// Returns where the caret is, for the input method's own window.
    pub fn paint(&mut self, g: &mut Canvas, t: &Theme, area: R, focus: bool, hint: &str) -> R {
        if let Some((x, select)) = self.clicked.take() {
            self.caret = g.fonts.caret_at(&self.text, x - area.x + self.scroll);
            while !self.text.is_char_boundary(self.caret) {
                self.caret -= 1;
            }
            if !select {
                self.anchor = self.caret;
            }
        }
        let mut shown = self.text.clone();
        shown.insert_str(self.caret, &self.preedit);
        let range = self.selection();
        let caret = self.caret + self.preedit.len();
        let at = g.fonts.caret_positions(&shown, &[caret, range.start, range.end, self.caret]);
        let full = g.width_of(&shown, Font::Body);
        self.scroll = self.scroll.min(at[0]).max(at[0] - area.w + 2.0).min((full - area.w + 2.0).max(0.0)).max(0.0);
        let x = area.x + at[0] - self.scroll;
        let bar = R { x, y: area.y + 1.0, w: 1.0, h: area.h - 2.0 };
        g.clip(area);
        if shown.is_empty() {
            g.text(hint, area, t.muted, Font::Body, Align::Left);
        } else {
            if focus && !range.is_empty() && self.preedit.is_empty() {
                let (a, b) = (at[1].min(at[2]), at[1].max(at[2]));
                g.fill(R { x: area.x + a - self.scroll, w: b - a, ..area }, with_alpha(t.accent, 0.35));
            }
            g.text_scrolled(&shown, area, self.scroll, t.text);
            if !self.preedit.is_empty() {
                let (a, b) = (at[3].min(at[0]), at[3].max(at[0]));
                g.fill(R { x: area.x + a - self.scroll, y: area.bottom() - 1.0, w: b - a, h: 1.0 }, t.text);
            }
        }
        if focus {
            g.fill(bar, t.text);
        }
        g.unclip();
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_moving_and_deleting() {
        let mut e = Edit::default();
        e.insert("size:>1gb photos\n2024");
        assert_eq!(e.text, "size:>1gb photos2024");
        e.go(Move::WordLeft, false);
        e.insert("X");
        assert_eq!(e.text, "size:>1gb Xphotos2024");
        e.go(Move::Home, true);
        assert_eq!(e.selected(), "size:>1gb X");
        e.delete(true, false);
        assert_eq!(e.text, "photos2024");
        e.go(Move::Right, false);
        e.delete(false, false);
        e.delete(false, false);
        assert_eq!(e.text, "hotos2024");
        e.select_all();
        e.go(Move::Left, false);
        e.delete(true, true);
        assert_eq!(e.text, "");
        e.delete(true, false);
        e.insert(&"x".repeat(5000));
        assert_eq!(e.text.len(), MAX_LEN);
    }

    #[test]
    fn arrows_follow_arabic_text() {
        let mut e = Edit::default();
        e.set("ملف 1");
        e.go(Move::Home, false);
        e.go(Move::Left, false); // forward in Arabic
        e.insert("ا");
        assert_eq!(e.text, "مالف 1");
        e.set("e\u{301}👨‍👩‍👧");
        e.delete(false, false); // a family is one step
        assert_eq!(e.text, "e\u{301}");
        e.delete(false, false);
        assert_eq!(e.text, "");
    }
}
