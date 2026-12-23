//! Draws shapes and text into plain pixels. Positions are in layout units; `scale` turns them into
//! pixels, so everything has the same size on every screen.
use cosmic_text::SwashContent;

use super::icons::{self, Icon};
use super::text::{Font, Fonts};
use super::theme::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}

impl R {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn inset(&self, dx: f32, dy: f32) -> R {
        r(self.x + dx, self.y + dy, self.w - 2.0 * dx, self.h - 2.0 * dy)
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Whole pixels: left, top, right, bottom.
type Px = [i32; 4];

pub struct Canvas {
    pub width: usize,
    pub height: usize,
    /// `0xFFRRGGBB`
    pub pixels: Vec<u32>,
    pub scale: f32,
    pub fonts: Fonts,
    clip: Px,
}

/// `cover` from 0 to 255.
fn blend(to: &mut u32, c: Color, cover: u32) {
    if cover >= 255 {
        *to = c | 0xFF00_0000;
    } else if cover > 0 {
        let keep = 255 - cover;
        let part = |shift: u32| {
            let v = (c >> shift & 255) * cover + (*to >> shift & 255) * keep + 127;
            (v / 255) << shift
        };
        *to = 0xFF00_0000 | part(16) | part(8) | part(0);
    }
}

fn cover(c: Color, part: f32) -> u32 {
    ((c >> 24) as f32 * part.clamp(0.0, 1.0) + 0.5) as u32
}

impl Canvas {
    pub fn new(fonts: Fonts, width: usize, height: usize, scale: f32) -> Self {
        let mut c = Canvas { width: 0, height: 0, pixels: Vec::new(), scale, fonts, clip: [0; 4] };
        c.resize(width, height, scale);
        c
    }

    pub fn resize(&mut self, width: usize, height: usize, scale: f32) {
        self.fonts.set_scale(scale);
        self.scale = scale;
        (self.width, self.height) = (width, height);
        self.pixels.resize(width * height, 0xFF00_0000);
        self.unclip();
    }

    /// In layout units.
    pub fn size(&self) -> (f32, f32) {
        (self.width as f32 / self.scale, self.height as f32 / self.scale)
    }

    /// Edges that lie on whole pixels look sharp.
    pub fn px(&self, a: R) -> Px {
        [a.x, a.y, a.right(), a.bottom()].map(|v| (v * self.scale).round() as i32)
    }

    pub fn clip(&mut self, a: R) {
        let p = self.px(a);
        self.unclip();
        self.clip = self.visible(p);
    }
    pub fn unclip(&mut self) {
        self.clip = [0, 0, self.width as i32, self.height as i32];
    }
    fn visible(&self, p: Px) -> Px {
        let c = self.clip;
        let (x0, y0) = (p[0].max(c[0]), p[1].max(c[1]));
        [x0, y0, p[2].min(c[2]).max(x0), p[3].min(c[3]).max(y0)]
    }

    fn span(&mut self, y: i32, x0: i32, x1: i32, c: Color) {
        let row = &mut self.pixels[y as usize * self.width..][x0 as usize..x1 as usize];
        if c >> 24 == 255 {
            row.fill(c);
        } else {
            row.iter_mut().for_each(|p| blend(p, c, c >> 24));
        }
    }

    /// Calls `distance` for the middle of each pixel; negative is inside the shape.
    fn shape(&mut self, area: Px, c: Color, distance: impl Fn(f32, f32) -> f32) {
        let [x0, y0, x1, y1] = self.visible(area);
        for y in y0..y1 {
            let row = &mut self.pixels[y as usize * self.width..][x0 as usize..x1 as usize];
            for (x, p) in (x0..).zip(row) {
                blend(p, c, cover(c, 0.5 - distance(x as f32 + 0.5, y as f32 + 0.5)));
            }
        }
    }

    pub fn fill(&mut self, a: R, c: Color) {
        let mut p = self.px(a);
        // A thin line must not disappear between two pixels.
        p[2] = p[2].max(p[0] + i32::from(a.w > 0.0));
        p[3] = p[3].max(p[1] + i32::from(a.h > 0.0));
        let [x0, y0, x1, y1] = self.visible(p);
        for y in y0..y1 {
            self.span(y, x0, x1, c);
        }
    }

    pub fn round(&mut self, a: R, radius: f32, c: Color) {
        let p = self.px(a);
        let rad = (radius * self.scale).min((p[2] - p[0]) as f32 / 2.0).min((p[3] - p[1]) as f32 / 2.0).max(0.0);
        let k = rad.ceil() as i32;
        let (left, top) = (p[0] as f32 + rad, p[1] as f32 + rad);
        let (right, bottom) = (p[2] as f32 - rad, p[3] as f32 - rad);
        let distance = move |x: f32, y: f32| {
            let dx = (left - x).max(x - right).max(0.0);
            let dy = (top - y).max(y - bottom).max(0.0);
            dx.hypot(dy) - rad
        };
        // Only the corners need care; the rest is filled in one go.
        for (y0, y1) in [(p[1], p[1] + k), (p[3] - k, p[3])] {
            self.shape([p[0], y0, p[0] + k, y1], c, distance);
            self.shape([p[2] - k, y0, p[2], y1], c, distance);
        }
        for part in [[p[0] + k, p[1], p[2] - k, p[1] + k], [p[0], p[1] + k, p[2], p[3] - k], [p[0] + k, p[3] - k, p[2] - k, p[3]]] {
            let [x0, y0, x1, y1] = self.visible(part);
            for y in y0..y1 {
                self.span(y, x0, x1, c);
            }
        }
    }

    pub fn outline(&mut self, a: R, radius: f32, c: Color, width: f32) {
        let p = self.px(a);
        let half = (width * self.scale).max(1.0) / 2.0;
        let rad = (radius * self.scale).min((p[2] - p[0]) as f32 / 2.0).min((p[3] - p[1]) as f32 / 2.0).max(0.0);
        let (cx, cy) = ((p[0] + p[2]) as f32 / 2.0, (p[1] + p[3]) as f32 / 2.0);
        let (hw, hh) = ((p[2] - p[0]) as f32 / 2.0, (p[3] - p[1]) as f32 / 2.0);
        let distance = move |x: f32, y: f32| {
            let (dx, dy) = ((x - cx).abs() - hw + rad, (y - cy).abs() - hh + rad);
            let edge = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - rad;
            (edge + half).abs() - half
        };
        let k = (rad + half * 2.0).ceil() as i32;
        let (top, bottom) = ((p[1] + k).min(p[3]), (p[3] - k).max(p[1] + k).min(p[3]));
        self.shape([p[0], p[1], p[2], top], c, distance);
        self.shape([p[0], bottom, p[2], p[3]], c, distance);
        let side = ((half * 2.0).ceil() as i32 + 1).min((p[2] - p[0]) / 2);
        self.shape([p[0], top, p[0] + side, bottom], c, distance);
        self.shape([p[2] - side, top, p[2], bottom], c, distance);
    }

    pub fn disc(&mut self, cx: f32, cy: f32, rad: f32, c: Color) {
        let s = self.scale;
        let (x, y, rad) = (cx * s, cy * s, rad * s);
        let area = [(x - rad).floor(), (y - rad).floor(), (x + rad).ceil(), (y + rad).ceil()].map(|v| v as i32);
        self.shape(area, c, |px, py| (px - x).hypot(py - y) - rad);
    }

    /// Part of a ring; angles in radians, clockwise from the top.
    pub fn arc(&mut self, (cx, cy): (f32, f32), (inner, outer): (f32, f32), from: f32, sweep: f32, c: Color) {
        let s = self.scale;
        let (x, y, inner, outer) = (cx * s, cy * s, inner * s, outer * s);
        let area = [(x - outer).floor(), (y - outer).floor(), (x + outer).ceil(), (y + outer).ceil()].map(|v| v as i32);
        let full = sweep >= std::f32::consts::TAU - 0.001;
        let half = sweep.min(std::f32::consts::TAU) / 2.0;
        let (ms, mc) = (from + half).sin_cos(); // direction of the middle
        let (es, ec) = half.sin_cos();
        self.shape(area, c, |px, py| {
            let (dx, dy) = (px - x, py - y);
            let d = dx.hypot(dy);
            let ring = (d - outer).max(inner - d);
            if ring > 0.5 || full {
                return ring;
            }
            // Turned so that the middle of the slice points up, and mirrored to one side.
            let (along, side) = (dx * ms - dy * mc, (dx * mc + dy * ms).abs());
            let edge = side * ec - along * es; // distance to the straight edge, for either half
            ring.max(edge)
        });
    }

    /// Connected lines with round ends.
    pub fn polyline(&mut self, points: &[(f32, f32)], width: f32, c: Color) {
        let s = self.scale;
        let half = width * s / 2.0;
        for pair in points.windows(2) {
            let (a, b) = ((pair[0].0 * s, pair[0].1 * s), (pair[1].0 * s, pair[1].1 * s));
            let pad = half + 1.0;
            let area =
                [(a.0.min(b.0) - pad).floor(), (a.1.min(b.1) - pad).floor(), (a.0.max(b.0) + pad).ceil(), (a.1.max(b.1) + pad).ceil()];
            self.shape(area.map(|v| v as i32), c, |x, y| icons::to_segment((x, y), a, b) - half);
        }
    }

    /// Pixels as they are when the sizes match, otherwise stretched.
    pub fn image(&mut self, a: R, pixels: &[u32], width: usize, height: usize) {
        let p = self.px(a);
        let (w, h) = ((p[2] - p[0]).max(1) as usize, (p[3] - p[1]).max(1) as usize);
        let [x0, y0, x1, y1] = self.visible(p);
        for y in y0..y1 {
            let from = &pixels[(y - p[1]) as usize * height / h * width..][..width];
            let row = &mut self.pixels[y as usize * self.width..][x0 as usize..x1 as usize];
            if w == width {
                row.copy_from_slice(&from[(x0 - p[0]) as usize..][..row.len()]);
            } else {
                for (x, to) in (x0 - p[0]..).zip(row) {
                    *to = from[x as usize * width / w];
                }
            }
        }
    }

    pub fn width_of(&mut self, text: &str, font: Font) -> f32 {
        self.fonts.width(text, font)
    }

    /// One line, centred vertically, shortened with "…" when it is too long.
    pub fn text(&mut self, text: &str, a: R, c: Color, font: Font, align: Align) {
        let p = self.px(a);
        let area = self.visible(p);
        if text.is_empty() || a.w <= 2.0 || area[0] >= area[2] || area[1] >= area[3] {
            return;
        }
        let space = (p[2] - p[0]) as f32;
        // The uncut version is right in most cases and does not depend on the width.
        let cut = self.fonts.lay(text, font, None).width > space + 0.5;
        let laid = self.fonts.lay(text, font, cut.then_some(space));
        let left = match align {
            Align::Left => 0.0,
            Align::Center => (space - laid.width) / 2.0,
            Align::Right => space - laid.width,
        };
        let x = p[0] + left.max(0.0).round() as i32;
        let y = p[1] + (((p[3] - p[1]) as f32 - laid.height) / 2.0).round() as i32;
        let glyphs = laid.glyphs.clone();
        self.glyphs(&glyphs, (x, y), area, c);
    }

    /// Text that may be wider than its place and is moved sideways, for the text box.
    pub fn text_scrolled(&mut self, text: &str, a: R, shift: f32, c: Color) {
        let p = self.px(a);
        let laid = self.fonts.lay(text, Font::Body, None);
        let y = p[1] + (((p[3] - p[1]) as f32 - laid.height) / 2.0).round() as i32;
        let glyphs = laid.glyphs.clone();
        self.glyphs(&glyphs, (p[0] - (shift * self.scale).round() as i32, y), self.visible(p), c);
    }

    fn glyphs(&mut self, glyphs: &[(i32, i32, cosmic_text::CacheKey)], (x, y): (i32, i32), area: Px, c: Color) {
        for (gx, gy, key) in glyphs {
            let Some(img) = self.fonts.image(*key) else { continue };
            let (left, top) = (x + gx + img.placement.left, y + gy - img.placement.top);
            let (w, h) = (img.placement.width as i32, img.placement.height as i32);
            let (x0, x1) = (left.max(area[0]), (left + w).min(area[2]));
            for py in top.max(area[1])..(top + h).min(area[3]) {
                if x0 >= x1 {
                    break;
                }
                let row = &mut self.pixels[py as usize * self.width..][x0 as usize..x1 as usize];
                let at = ((py - top) * w + (x0 - left)) as usize;
                match img.content {
                    SwashContent::Color => {
                        for (to, s) in row.iter_mut().zip(img.data[at * 4..].as_chunks::<4>().0) {
                            let color = u32::from(s[0]) << 16 | u32::from(s[1]) << 8 | u32::from(s[2]);
                            blend(to, color, u32::from(s[3]) * (c >> 24) / 255);
                        }
                    }
                    _ => {
                        for (to, s) in row.iter_mut().zip(&img.data[at..]) {
                            blend(to, c, u32::from(*s) * (c >> 24) / 255);
                        }
                    }
                }
            }
        }
    }

    /// `size` is the edge of the icon; it is centred in `a`.
    pub fn icon(&mut self, icon: Icon, a: R, c: Color, size: f32) {
        let s = self.scale;
        let edge = (size * s).round().max(1.0);
        let left = ((a.x + a.w / 2.0) * s - edge / 2.0).round();
        let top = ((a.y + a.h / 2.0) * s - edge / 2.0).round();
        let k = edge / 16.0;
        let half = (icon.weight() * k / 2.0).max(0.55);
        let lines = icon.lines();
        let area = [left - 1.0, top - 1.0, left + edge + 1.0, top + edge + 1.0].map(|v| v as i32);
        self.shape(area, c, |x, y| {
            let p = ((x - left) / k, (y - top) / k);
            lines.iter().map(|l| icons::to_segment(p, l.a, l.b) * k - half * l.weight).fold(f32::MAX, f32::min)
        });
    }
}
