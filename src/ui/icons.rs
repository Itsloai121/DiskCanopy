//! The app's own symbols, drawn as lines on a 16 x 16 grid.
use std::sync::OnceLock;

type P = (f32, f32);

#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub a: P,
    pub b: P,
    /// Compared with the icon's normal line.
    pub weight: f32,
}

macro_rules! icons {
    ($($name:ident = $path:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Icon { $($name),* }
        impl Icon {
            pub const ALL: &[Icon] = &[$(Icon::$name),*];
            const PATHS: &[&str] = &[$($path),*];
        }
    };
}

// M move, L line to, Z close, O circle (x y radius), A arc (x y radius from to; degrees clockwise
// from the top), D dot (x y size).
icons! {
    Folder = "M 2 4 L 2 12.5 L 14 12.5 L 14 5 L 8 5 L 6.5 3.2 L 2 3.2 Z",
    Add = "M 8 3 L 8 13 M 3 8 L 13 8",
    Refresh = "A 8 8 5.3 60 340 M 12.8 2.4 L 12.8 5.6 L 9.6 5.6",
    Stop = "M 4 4 L 12 4 L 12 12 L 4 12 Z",
    Down = "M 3 5.5 L 8 10.5 L 13 5.5",
    Right = "M 5.5 3 L 10.5 8 L 5.5 13",
    Up = "M 8 13.5 L 8 3 M 3.8 7 L 8 2.8 L 12.2 7",
    SortUp = "M 3 10.5 L 8 5.5 L 13 10.5",
    Search = "O 6.8 6.8 4.3 M 10 10 L 13.8 13.8",
    Export = "M 8 10 L 8 2.5 M 5 5.3 L 8 2.3 L 11 5.3 M 3 8.5 L 3 13.3 L 13 13.3 L 13 8.5",
    Sun = "O 8 8 2.8 M 8 1.5 L 8 2.9 M 8 13.1 L 8 14.5 M 1.5 8 L 2.9 8 M 13.1 8 L 14.5 8 M 3.4 3.4 L 4.4 4.4 M 11.6 11.6 L 12.6 12.6 M 3.4 12.6 L 4.4 11.6 M 11.6 4.4 L 12.6 3.4",
    Moon = "A 8 8 5.8 40 320 A 11.6 4.2 4.9 145 305",
    More = "D 3 8 2 D 8 8 2 D 13 8 2",
    Map = "M 2 3 L 14 3 L 14 13 L 2 13 Z M 8.5 3 L 8.5 13 M 8.5 7.5 L 14 7.5 M 11.5 7.5 L 11.5 13",
    Pie = "O 8 8 5.8 O 8 8 2.4 M 8 2.2 L 8 5.6 M 10.1 9.2 L 13 10.9",
    List = "M 5.5 4 L 14 4 M 5.5 8 L 14 8 M 5.5 12 L 14 12 D 2.5 4 1.4 D 2.5 8 1.4 D 2.5 12 1.4",
    Tag = "M 8.3 2.3 L 13.7 2.3 L 13.7 7.7 L 7.7 13.7 L 2.3 8.3 Z D 11 5 1.5",
    Clock = "O 8 8 5.8 M 8 4.6 L 8 8.2 L 10.6 9.6",
    Sort = "M 2 4 L 14 4 M 2 8 L 10.5 8 M 2 12 L 6.5 12",
    People = "O 6 5.2 2.4 A 6 13.6 4.3 280 440 M 10.8 3 L 11.2 3 A 11 5.2 2.2 0 180 A 10.6 13.6 3.9 20 80",
    History = "A 8.5 8 5.5 280 580 M 1.4 5.4 L 3.2 7.9 L 5.8 6.2 M 8.5 5 L 8.5 8.3 L 10.8 9.6",
    Copies = "M 5.5 5.5 L 13.5 5.5 L 13.5 13.5 L 5.5 13.5 Z M 3.6 10.5 L 2.5 10.5 L 2.5 2.5 L 10.5 2.5 L 10.5 3.6",
    Close = "M 3.5 3.5 L 12.5 12.5 M 12.5 3.5 L 3.5 12.5",
    Delete = "M 2.5 4.2 L 13.5 4.2 M 6 4 L 6 2.3 L 10 2.3 L 10 4 M 4 4.2 L 4.6 13.6 L 11.4 13.6 L 12 4.2 M 6.7 6.8 L 6.9 11.2 M 9.3 6.8 L 9.1 11.2",
    Warning = "M 8 2.3 L 14.3 13.3 L 1.7 13.3 Z M 8 6.3 L 8 9.4 D 8 11.3 1.3",
    Info = "O 8 8 5.8 M 8 7.4 L 8 11 D 8 5.1 1.4",
    Check = "M 3 8.4 L 6.5 12 L 13.2 4.4",
    Levels = "M 2 3.5 L 9 3.5 M 5 8 L 14 8 M 5 12.5 L 14 12.5 M 2.6 3.5 L 2.6 12.5 L 5 12.5 M 2.6 8 L 5 8",
    Open = "M 2 12.8 L 2 3.2 L 6.3 3.2 L 7.8 5 L 12.6 5 L 12.6 7 M 2 12.8 L 4.4 7 L 15 7 L 12.6 12.8 Z",
}

impl Icon {
    pub(super) fn weight(self) -> f32 {
        match self {
            Icon::Down | Icon::Right | Icon::SortUp | Icon::Close | Icon::Check => 1.9, // used at small sizes
            _ => 1.15,
        }
    }

    pub(super) fn lines(self) -> &'static [Line] {
        static LINES: OnceLock<Vec<Vec<Line>>> = OnceLock::new();
        &LINES.get_or_init(|| Icon::PATHS.iter().map(|p| parse(p)).collect())[self as usize]
    }
}

fn parse(path: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let (mut start, mut at) = ((0.0, 0.0), (0.0, 0.0));
    let mut words = path.split(' ');
    while let Some(command) = words.next() {
        let mut n = || words.next().and_then(|w| w.parse::<f32>().ok()).expect("icon paths are complete");
        let mut line = |a, b, weight| out.push(Line { a, b, weight });
        match command {
            "M" => {
                at = (n(), n());
                start = at;
            }
            "L" => {
                let to = (n(), n());
                line(at, to, 1.0);
                at = to;
            }
            "Z" => line(at, start, 1.0),
            "D" => {
                let p = (n(), n());
                line(p, p, n());
            }
            "O" | "A" => {
                let (x, y, rad) = (n(), n(), n());
                let (from, to) = if command == "A" { (n(), n()) } else { (0.0, 360.0) };
                const STEPS: usize = 24;
                let point = |i: usize| {
                    let (s, c) = (from + (to - from) * i as f32 / STEPS as f32).to_radians().sin_cos();
                    (x + rad * s, y - rad * c)
                };
                (0..STEPS).for_each(|i| line(point(i), point(i + 1), 1.0));
            }
            other => unreachable!("unknown icon command {other}"),
        }
    }
    out
}

/// Distance from a point to a line between two points.
pub(super) fn to_segment(p: P, a: P, b: P) -> f32 {
    let (bx, by) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let length = bx * bx + by * by;
    let t = if length > 0.0 { ((px * bx + py * by) / length).clamp(0.0, 1.0) } else { 0.0 };
    (px - bx * t).hypot(py - by * t)
}
