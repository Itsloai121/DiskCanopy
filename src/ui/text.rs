//! Fonts: shaping, right-to-left text, shortening and measuring.
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, Cursor, Ellipsize, EllipsizeHeightLimit, Family, FontSystem, Metrics, Shaping, SwashCache, SwashImage,
    Weight, Wrap,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    Body,
    Small,
    Semi,
    Title,
    Big,
}

impl Font {
    fn size(self) -> f32 {
        match self {
            Font::Body | Font::Semi => 12.5,
            Font::Small => 11.5,
            Font::Title => 17.0,
            Font::Big => 26.0,
        }
    }
    fn weight(self) -> Weight {
        if matches!(self, Font::Body | Font::Small) { Weight::NORMAL } else { Weight::SEMIBOLD }
    }
}

/// A line of text that is ready to draw, in pixels.
pub struct Laid {
    text: String,
    font: Font,
    limit: u32, // 0 = not shortened
    pub glyphs: Vec<(i32, i32, CacheKey)>,
    pub width: f32,
    pub height: f32,
}

pub struct Fonts {
    system: FontSystem,
    images: SwashCache,
    family: String,
    scale: f32,
    /// Shaping is the slowest part of a frame, so the results are kept.
    lines: HashMap<u64, Laid>,
    hasher: RandomState,
}

/// Keeps the ending of a name at its right end, as file managers do, also when it starts in Arabic.
const LEFT_TO_RIGHT: &str = "\u{200E}";

/// What is drawn for a text.
fn drawable(text: &str) -> String {
    // Line breaks in file names would start a second line. The invisible signs that turn text
    // around could make "photo\u{202E}gpj.exe" look like a picture.
    let odd = |c: char| c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
    let mut out = String::with_capacity(text.len() + 3);
    out.push_str(&LEFT_TO_RIGHT[..lead(text)]);
    out.extend(text.chars().map(|c| if odd(c) { '\u{FFFD}' } else { c }));
    out
}

/// How many bytes [`drawable`] puts in front.
fn lead(text: &str) -> usize {
    let right_to_left =
        |c: char| matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}' | '\u{10800}'..='\u{1EFFF}');
    if text.chars().any(right_to_left) { LEFT_TO_RIGHT.len() } else { 0 }
}

/// The first of these that is installed is used.
const FAMILIES: &[&str] = if cfg!(windows) {
    &["Segoe UI", "Tahoma", "Arial"]
} else if cfg!(target_os = "macos") {
    &["Helvetica Neue", "Helvetica", "Arial"]
} else {
    &["Inter", "Noto Sans", "Ubuntu", "Cantarell", "Open Sans", "DejaVu Sans", "Liberation Sans"]
};

impl Fonts {
    /// None when the computer has no usable font at all.
    pub fn new(scale: f32) -> Option<Self> {
        let system = FontSystem::new();
        let installed = |name: &str| system.db().faces().any(|f| f.families.iter().any(|(n, _)| n == name));
        let family = FAMILIES.iter().find(|n| installed(n)).map(|n| (*n).to_owned());
        let family = family.or_else(|| Some(system.db().faces().next()?.families.first()?.0.clone()))?;
        Some(Fonts { system, images: SwashCache::new(), family, scale, lines: HashMap::new(), hasher: RandomState::new() })
    }

    pub fn set_scale(&mut self, scale: f32) {
        if self.scale != scale {
            self.scale = scale;
            self.lines.clear();
            self.images = SwashCache::new();
        }
    }

    fn shape(&mut self, text: &str, font: Font, limit: Option<f32>) -> Buffer {
        let size = font.size() * self.scale;
        let mut b = Buffer::new_empty(Metrics::new(size, (size * 1.35).ceil()));
        b.set_wrap(Wrap::None);
        if limit.is_some() {
            b.set_ellipsize(Ellipsize::End(EllipsizeHeightLimit::Lines(1)));
        }
        b.set_size(limit, None);
        let attrs = Attrs::new().family(Family::Name(&self.family)).weight(font.weight());
        b.set_text(text, &attrs, Shaping::Advanced, Some(Align::Left));
        b.shape_until_scroll(&mut self.system, false);
        b
    }

    /// `limit` is the space in pixels; longer text ends in "…".
    pub fn lay(&mut self, text: &str, font: Font, limit: Option<f32>) -> &Laid {
        if self.lines.len() > 6000 {
            self.lines.clear();
        }
        let limit_px = limit.map_or(0, |l| l.max(1.0) as u32);
        let key = self.hasher.hash_one((text, font, limit_px));
        let known = self.lines.get(&key).is_some_and(|l| l.text == text && l.font == font && l.limit == limit_px);
        if !known {
            let b = self.shape(&drawable(text), font, limit);
            let mut laid =
                Laid { text: text.into(), font, limit: limit_px, glyphs: Vec::new(), width: 0.0, height: b.metrics().line_height };
            if let Some(run) = b.layout_runs().next() {
                laid.width = run.line_w;
                laid.glyphs.extend(run.glyphs.iter().map(|g| {
                    let p = g.physical((0.0, run.line_y), 1.0);
                    (p.x, p.y, p.cache_key)
                }));
            }
            self.lines.insert(key, laid);
        }
        &self.lines[&key]
    }

    /// In layout units.
    pub fn width(&mut self, text: &str, font: Font) -> f32 {
        let scale = self.scale;
        self.lay(text, font, None).width / scale
    }

    pub fn image(&mut self, key: CacheKey) -> Option<&SwashImage> {
        self.images.get_image(&mut self.system, key).as_ref()
    }

    /// Cuts text into lines that fit, also in the middle of a long path.
    pub fn wrap(&mut self, text: &str, font: Font, width: f32) -> Vec<String> {
        let clean = drawable(text);
        let mut b = self.shape(&clean, font, None);
        b.set_wrap(Wrap::WordOrGlyph);
        b.set_size(Some(width * self.scale), None);
        b.shape_until_scroll(&mut self.system, false);
        let line = |r: cosmic_text::LayoutRun| {
            let from = r.glyphs.iter().map(|g| g.start).min().unwrap_or(0);
            let to = r.glyphs.iter().map(|g| g.end).max().unwrap_or(0);
            clean.get(from..to).unwrap_or_default().trim_end().to_owned()
        };
        b.layout_runs().map(line).collect()
    }

    /// For the text box: where the caret stands in front of each of the given byte positions.
    pub fn caret_positions(&mut self, text: &str, at: &[usize]) -> Vec<f32> {
        let b = self.shape(&drawable(text), Font::Body, None);
        let (scale, lead) = (self.scale, lead(text));
        let find = |i: &usize| b.layout_runs().next().and_then(|r| r.cursor_position(&Cursor::new(0, *i + lead))).unwrap_or(0.0) / scale;
        at.iter().map(find).collect()
    }

    /// For the text box: the byte position closest to `x`.
    pub fn caret_at(&mut self, text: &str, x: f32) -> usize {
        let b = self.shape(&drawable(text), Font::Body, None);
        b.hit(x * self.scale, 1.0).map_or(text.len(), |c| c.index.saturating_sub(lead(text)).min(text.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_disguise_their_ending() {
        assert_eq!(drawable("photo\u{202E}gpj.exe"), "photo\u{FFFD}gpj.exe");
        assert_eq!(drawable("two\nlines"), "two\u{FFFD}lines");
        assert_eq!(drawable("plain.txt"), "plain.txt");
        assert_eq!(drawable("ملف.txt"), "\u{200E}ملف.txt");
    }

    #[test]
    fn the_caret_finds_its_place_in_both_directions() {
        let mut f = Fonts::new(1.0).unwrap();
        for text in ["hello", "ملف", "ملف.txt", "a ملف b"] {
            for (i, x) in
                text.char_indices().map(|(i, _)| i).zip(f.caret_positions(text, &text.char_indices().map(|(i, _)| i).collect::<Vec<_>>()))
            {
                assert!(x >= 0.0, "{text} {i}");
                assert!(text.is_char_boundary(f.caret_at(text, x)));
            }
        }
        assert_eq!(f.caret_at("hello", 1000.0), 5);
        assert_eq!(f.caret_at("hello", 0.0), 0);
    }
}
