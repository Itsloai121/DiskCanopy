//! Formatting, name comparison and wildcard matching.
use std::borrow::Cow;
use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, TimeZone};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Unit {
    #[default]
    Auto,
    Bytes,
    KB,
    MB,
    GB,
    TB,
}

impl Unit {
    pub const ALL: [Unit; 6] = [Unit::Auto, Unit::Bytes, Unit::KB, Unit::MB, Unit::GB, Unit::TB];
}

/// `1234567` -> `1,234,567`
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn with_thousands(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    match s.split_once('.') {
        Some((whole, frac)) => format!("{}.{frac}", format_count(whole.parse().unwrap_or(0))),
        None => format_count(s.parse().unwrap_or(0)),
    }
}

pub fn format_size(bytes: u64, unit: Unit) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    match unit {
        Unit::Bytes => format_count(bytes) + " B",
        Unit::KB => with_thousands(b / K, 1) + " KB",
        Unit::MB => with_thousands(b / K.powi(2), 1) + " MB",
        Unit::GB => with_thousands(b / K.powi(3), 2) + " GB",
        Unit::TB => with_thousands(b / K.powi(4), 3) + " TB",
        Unit::Auto if bytes < 1024 => format_count(bytes) + " B",
        Unit::Auto => {
            let names = ["KB", "MB", "GB", "TB", "PB", "EB"];
            let (mut v, mut i) = (b / K, 0);
            // 1023.95 would print as "1024.0", so step up slightly early.
            while v >= 1023.95 && i + 1 < names.len() {
                v /= K;
                i += 1;
            }
            format!("{v:.1} {}", names[i])
        }
    }
}

pub fn format_delta(bytes: i64, unit: Unit) -> String {
    match bytes {
        0 => "0 B".into(),
        b if b < 0 => format!("\u{2212}{}", format_size(b.unsigned_abs(), unit)),
        b => format!("+{}", format_size(b.unsigned_abs(), unit)),
    }
}

pub fn format_percent(fraction: f64) -> String {
    let f = if fraction >= 0.0 { fraction } else { 0.0 };
    format!("{:.1} %", f * 100.0)
}

/// Local time, or an empty text for an unknown moment.
pub fn format_date(unix: u32, with_time: bool) -> String {
    if unix == 0 {
        return String::new();
    }
    let pattern = if with_time { "%Y-%m-%d %H:%M" } else { "%Y-%m-%d" };
    match Local.timestamp_opt(i64::from(unix), 0).earliest() {
        Some(t) => t.format(pattern).to_string(),
        None => String::new(),
    }
}

pub fn format_duration(seconds: f64) -> String {
    if seconds < 10.0 {
        format!("{seconds:.2} s")
    } else if seconds < 60.0 {
        format!("{seconds:.1} s")
    } else {
        let total = seconds as u64;
        format!("{} min {} s", total / 60, total % 60)
    }
}

pub fn unix_now() -> u32 {
    let s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    s.min(u64::from(u32::MAX - 1)) as u32
}

/// File names are bytes, because no system promises valid text. This is how they are shown.
pub fn show(name: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(name)
}

pub fn lower_char(c: char) -> char {
    if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) }
}

pub fn lower(s: &str) -> String {
    s.chars().map(lower_char).collect()
}

/// Order used for names: digit runs compare by value, everything else ignores upper and lower case.
pub fn compare_names(a: &[u8], b: &[u8]) -> Ordering {
    let (a, b) = (show(a), show(b));
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let (n, m) = (digit_run(&mut x), digit_run(&mut y));
                let order = n.len().cmp(&m.len()).then_with(|| n.cmp(&m));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(p), Some(q)) => {
                let order = lower_char(p).cmp(&lower_char(q));
                if order != Ordering::Equal {
                    return order;
                }
                x.next();
                y.next();
            }
        }
    }
}

fn digit_run(it: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut out = String::new();
    while let Some(c) = it.next_if(char::is_ascii_digit) {
        if c != '0' || !out.is_empty() {
            out.push(c);
        }
    }
    out
}

pub fn same_ignoring_case(a: &[u8], b: &[u8]) -> bool {
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a == b || show(a).chars().map(lower_char).eq(show(b).chars().map(lower_char))
}

/// `*` and `?` wildcards, ignoring case, over the whole text. `pattern` must already be lower case.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern.is_ascii() && text.is_ascii() {
        return wildcard(pattern.as_bytes(), text.as_bytes(), |p, t| *p == b'?' || *p == t.to_ascii_lowercase(), |p| *p == b'*');
    }
    let chars = |s: &str| s.chars().collect::<Vec<char>>();
    wildcard(&chars(pattern), &chars(text), |p, t| *p == '?' || *p == lower_char(*t), |p| *p == '*')
}

fn wildcard<T>(p: &[T], t: &[T], same: impl Fn(&T, &T) -> bool, is_star: impl Fn(&T) -> bool) -> bool {
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && is_star(&p[pi]) {
            star = Some((pi, ti));
            pi += 1;
        } else if pi < p.len() && same(&p[pi], &t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some((s, mark)) = star {
            pi = s + 1;
            ti = mark + 1;
            star = Some((s, mark + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(is_star)
}

/// `needle` must already be lower case.
pub fn contains_ignoring_case(text: &str, needle: &str) -> bool {
    if text.is_ascii() {
        let (t, n) = (text.as_bytes(), needle.as_bytes());
        return n.is_empty() || t.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n));
    }
    lower(text).contains(needle)
}

/// Without the dot. Empty when there is none, or when it does not look like an extension.
pub fn extension(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|c| *c == b'.') {
        None | Some(0) => &[],
        Some(dot) => {
            let e = &name[dot + 1..];
            if e.len() > 24 || e.contains(&b' ') { &[] } else { e }
        }
    }
}

/// Parts between separators, trimmed, without empty ones.
pub fn split_list(s: &str, sep: char) -> Vec<String> {
    s.split(sep).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

fn leading_number(s: &str) -> Option<(f64, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
    Some((s[..end].parse().ok()?, s[end..].trim()))
}

/// `1.5gb` -> bytes
pub fn parse_size(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    let (v, unit) = leading_number(&t)?;
    let power = match unit {
        "" | "b" => 0,
        "k" | "kb" => 1,
        "m" | "mb" => 2,
        "g" | "gb" => 3,
        "t" | "tb" => 4,
        _ => return None,
    };
    let bytes = v * 1024f64.powi(power);
    (bytes <= 9e18).then_some(bytes as u64)
}

/// `30d`, `6m`, `2y` -> seconds
pub fn parse_age(s: &str) -> Option<u32> {
    let t = s.trim().to_ascii_lowercase();
    let (v, unit) = leading_number(&t)?;
    let days = match unit.chars().next() {
        None | Some('d') => 1.0,
        Some('h') => 1.0 / 24.0,
        Some('w') => 7.0,
        Some('m') => 30.44,
        Some('y') => 365.25,
        _ => return None,
    };
    Some((v * days * 86400.0).min(4e9) as u32)
}
