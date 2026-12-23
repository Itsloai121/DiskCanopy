//! Squarified treemap: the layout and a shaded picture, both made away from the window's thread.
use std::cmp::Ordering;

use super::Cancel;
use super::analysis::{Category, Metric};
use super::store::Store;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub r: Rect,
    pub node: u32,
    pub depth: u16,
    pub dir: bool,
    /// A folder with a title strip.
    pub header: bool,
    pub value: u64,
    /// More than 0: stands for this many items too small to draw; `node` is their folder.
    pub tiny: u32,
}

/// Colours are `0xAARRGGBB`.
#[derive(Clone)]
pub struct Style {
    pub background: u32,
    pub folder: u32,
    pub folder_alt: u32,
    pub category: [u32; 8],
    /// Pixels per layout unit.
    pub scale: f32,
    pub header_height: f32,
    pub header_depth: u16,
}

pub struct Treemap {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
    /// Folders come before what they contain. In pixels.
    pub items: Vec<Item>,
    pub root: u32,
}

impl Treemap {
    /// The deepest item under a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<&Item> {
        let inside = |r: &Rect| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h;
        self.items.iter().filter(|i| inside(&i.r)).max_by_key(|i| i.depth)
    }
    pub fn find(&self, node: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.node == node)
    }
}

/// Folders deeper than this are drawn as one block, so odd trees cannot exhaust the stack.
const MAX_DEPTH: u16 = 120;

/// None when cancelled.
pub fn build(s: &Store, root: u32, metric: Metric, width: usize, height: usize, style: &Style, cancel: Cancel) -> Option<Treemap> {
    let (width, height) = (width.clamp(1, 16384), height.clamp(1, 16384));
    let out = Treemap { width, height, pixels: vec![style.background; width * height], items: Vec::new(), root };
    let mut b = Builder { s, metric, style, out, cancel };
    if s.is_dir(root) && !b.folder(root, Rect { x: 0.0, y: 0.0, w: width as f32, h: height as f32 }, 0) {
        return None;
    }
    Some(b.out)
}

struct Child {
    node: u32,
    value: f64,
}

struct Builder<'a> {
    s: &'a Store,
    metric: Metric,
    style: &'a Style,
    out: Treemap,
    cancel: Cancel<'a>,
}

fn px(v: f32) -> i32 {
    v.round() as i32
}

impl Builder<'_> {
    /// Whole pixels inside the picture. None when nothing is left.
    fn pixels(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> Option<[usize; 4]> {
        let (x0, y0) = (x0.max(0), y0.max(0));
        let (x1, y1) = (x1.min(self.out.width as i32), y1.min(self.out.height as i32));
        (x1 > x0 && y1 > y0).then_some([x0 as usize, y0 as usize, x1 as usize, y1 as usize])
    }

    fn fill(&mut self, r: Rect, color: u32) {
        let Some([x0, y0, x1, y1]) = self.pixels(px(r.x), px(r.y), px(r.x + r.w), px(r.y + r.h)) else { return };
        for y in y0..y1 {
            self.out.pixels[y * self.out.width..][x0..x1].fill(color);
        }
    }

    /// One pixel of space between neighbours, then a soft light from the top left.
    fn tile(&mut self, r: Rect, color: u32) {
        let (x0, y0, mut x1, mut y1) = (px(r.x), px(r.y), px(r.x + r.w), px(r.y + r.h));
        x1 -= i32::from(x1 - x0 > 3);
        y1 -= i32::from(y1 - y0 > 3);
        let Some([x0, y0, x1, y1]) = self.pixels(x0, y0, x1, y1) else { return };
        let [cr, cg, cb] = [16, 8, 0].map(|s| (color >> s & 255) as f32);
        let (iw, ih) = (1.0 / (x1 - x0) as f32, 1.0 / (y1 - y0) as f32);
        for y in y0..y1 {
            let v = ((y - y0) as f32 + 0.5) * ih;
            let base = 1.08 - 0.26 * v * v;
            for (x, p) in self.out.pixels[y * self.out.width..][x0..x1].iter_mut().enumerate() {
                let u = (x as f32 + 0.5) * iw;
                let k = base - 0.12 * u * u;
                *p = 0xFF00_0000 | ((cr * k).min(255.0) as u32) << 16 | ((cg * k).min(255.0) as u32) << 8 | (cb * k).min(255.0) as u32;
            }
        }
    }

    /// False when cancelled.
    fn folder(&mut self, dir: u32, mut r: Rect, depth: u16) -> bool {
        if (self.cancel)() {
            return false;
        }
        let mut kids: Vec<Child> =
            self.s.children(dir).map(|i| Child { node: i, value: self.metric.of(self.s, i) as f64 }).filter(|c| c.value > 0.0).collect();
        let total: f64 = kids.iter().map(|c| c.value).sum();
        if kids.is_empty() {
            return true;
        }
        kids.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(Ordering::Equal).then(a.node.cmp(&b.node)));

        // Squarify (Bruls, Huizing, van Wijk): grow a row while its worst aspect ratio improves.
        let scale = f64::from(r.w) * f64::from(r.h) / total;
        let mut i = 0;
        while i < kids.len() && r.w > 0.5 && r.h > 0.5 {
            let big = kids[i].value * scale;
            if big < 1.5 || depth >= MAX_DEPTH {
                self.rest(dir, &kids[i..], r, depth); // too small to tell apart: draw it as one block
                break;
            }
            let side = f64::from(r.w.min(r.h));
            let (mut sum, mut best, mut end) = (0.0, f64::MAX, i);
            for k in &kids[i..] {
                let a = k.value * scale;
                let next = sum + a;
                let worst = (side * side * big / (next * next)).max(next * next / (side * side * a));
                if worst > best {
                    break;
                }
                (best, sum) = (worst, next);
                end += 1;
            }
            let thick = (sum / side) as f32;
            let column = r.w >= r.h;
            let mut at = 0.0;
            for k in &kids[i..end] {
                let len = (k.value * scale / sum * side) as f32;
                let c =
                    if column { Rect { x: r.x, y: r.y + at, w: thick, h: len } } else { Rect { x: r.x + at, y: r.y, w: len, h: thick } };
                at += len;
                if !self.place(k, c, depth) {
                    return false;
                }
            }
            if column {
                r.x += thick;
                r.w -= thick;
            } else {
                r.y += thick;
                r.h -= thick;
            }
            i = end;
        }
        true
    }

    fn rest(&mut self, dir: u32, kids: &[Child], r: Rect, depth: u16) {
        let sum: f64 = kids.iter().map(|k| k.value).sum();
        // Average colour of what is inside, toned down towards the folder colour.
        let mut mixed = [0.0f64; 3];
        for k in kids {
            let c = if self.s.is_dir(k.node) { Category::Other } else { Category::of_file(self.s.name(k.node)) };
            for (ch, m) in mixed.iter_mut().enumerate() {
                *m += k.value / sum * f64::from(self.style.category[c as usize] >> (ch * 8) & 255);
            }
        }
        let folder = self.style.folder;
        let color = mixed
            .iter()
            .enumerate()
            .fold(0xFF00_0000, |all, (ch, m)| all | ((m * 0.6 + f64::from(folder >> (ch * 8) & 255) * 0.4) as u32) << (ch * 8));
        self.tile(r, color);
        let tiny = kids.len() as u32;
        self.out.items.push(Item { r, node: dir, depth: depth + 1, dir: true, header: false, value: sum as u64, tiny });
    }

    fn place(&mut self, c: &Child, r: Rect, depth: u16) -> bool {
        if r.w < 1.0 && r.h < 1.0 {
            return true;
        }
        let dir = self.s.is_dir(c.node);
        let k = self.style.scale;
        let head = (self.style.header_height * k).round();
        let header = dir && depth < self.style.header_depth && r.w > 64.0 * k && r.h > head + 24.0 * k;
        self.out.items.push(Item { r, node: c.node, depth, dir, header, value: c.value as u64, tiny: 0 });
        if !dir {
            self.tile(r, self.style.category[Category::of_file(self.s.name(c.node)) as usize]);
            return true;
        }
        if header {
            let (gap, pad) = (k.round().max(1.0), (2.0 * k).round());
            let color = if depth.is_multiple_of(2) { self.style.folder } else { self.style.folder_alt };
            self.fill(Rect { w: r.w - gap, h: r.h - gap, ..r }, color);
            let inner = Rect { x: r.x + pad, y: r.y + head, w: r.w - 2.0 * pad - gap, h: r.h - head - pad - gap };
            return self.folder(c.node, inner, depth + 1);
        }
        if r.w * r.h < 6.0 {
            self.fill(r, self.style.folder_alt); // too small to show what is inside
            return true;
        }
        self.folder(c.node, r, depth + 1)
    }
}
