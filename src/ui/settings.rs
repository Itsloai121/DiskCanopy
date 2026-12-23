//! What the app remembers: one `key=value` line each. Unknown or broken lines are ignored.
use std::path::Path;

use crate::core::analysis::Metric;
use crate::core::report::write_file;
use crate::core::text::{Unit, split_list};

use super::app::View;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            ThemeChoice::System => system_dark,
            ThemeChoice::Light => false,
            ThemeChoice::Dark => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub unit: Unit,
    pub metric: Metric,
    /// Share of the width that the tree takes.
    pub split: f32,
    pub donut: bool,
    pub keep_history: bool,
    pub dup_min: u64,
    pub excludes: Vec<String>,
    pub view: View,
    pub position: Option<(i32, i32)>,
    /// In units that grow with the screen's scale, so the window looks equally big on every screen.
    pub size: (u32, u32),
    pub maximized: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeChoice::System,
            unit: Unit::Auto,
            metric: Metric::Size,
            split: 0.46,
            donut: true,
            keep_history: true,
            dup_min: 1 << 20,
            excludes: Vec::new(),
            view: View::Map,
            position: None,
            size: (1320, 840),
            maximized: false,
        }
    }
}

const THEMES: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];

fn pick<T: Copy>(all: &[T], v: &str) -> Option<T> {
    all.get(v.parse::<usize>().ok()?).copied()
}

fn place<T: PartialEq>(all: &[T], v: &T) -> usize {
    all.iter().position(|x| x == v).unwrap_or(0)
}

impl Settings {
    pub fn load(file: &Path) -> Settings {
        let text = std::fs::read(file).unwrap_or_default();
        let mut s = Settings::default();
        let (mut x, mut y) = (None, None);
        for line in String::from_utf8_lossy(&text).lines() {
            if let Some((k, v)) = line.trim().split_once('=') {
                match k {
                    "x" => x = v.parse().ok(),
                    "y" => y = v.parse().ok(),
                    _ => _ = s.set(k, v),
                }
            }
        }
        s.position = x.zip(y);
        s
    }

    fn set(&mut self, k: &str, v: &str) -> Option<()> {
        let yes = v != "0";
        match k {
            "theme" => self.theme = pick(&THEMES, v)?,
            "unit" => self.unit = pick(&Unit::ALL, v)?,
            "metric" => self.metric = pick(&Metric::ALL, v)?,
            "split" => self.split = (v.parse::<f32>().ok()? / 1000.0).clamp(0.18, 0.80),
            "donut" => self.donut = yes,
            "history" => self.keep_history = yes,
            "dupmin" => self.dup_min = v.parse::<u64>().ok()?.max(1),
            "excludes" => self.excludes = split_list(v, ';'),
            "view" => self.view = pick(&View::ALL, v)?,
            "w" => self.size.0 = v.parse::<u32>().ok()?.clamp(600, 10000),
            "h" => self.size.1 = v.parse::<u32>().ok()?.clamp(400, 10000),
            "max" => self.maximized = yes,
            _ => {}
        }
        Some(())
    }

    pub fn save(&self, file: &Path) -> Result<(), String> {
        let mut out = format!(
            "theme={}\nunit={}\nmetric={}\nsplit={}\ndonut={}\nhistory={}\ndupmin={}\nview={}\n",
            place(&THEMES, &self.theme),
            place(&Unit::ALL, &self.unit),
            place(&Metric::ALL, &self.metric),
            (self.split * 1000.0) as u32,
            u8::from(self.donut),
            u8::from(self.keep_history),
            self.dup_min,
            place(&View::ALL, &self.view),
        );
        if let Some((x, y)) = self.position {
            out += &format!("x={x}\ny={y}\n");
        }
        out += &format!("w={}\nh={}\nmax={}\n", self.size.0, self.size.1, u8::from(self.maximized));
        out += &format!("excludes={}\n", self.excludes.join("; "));
        write_file(file, |w| w.write_all(out.as_bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_and_bad_lines_do_not_hurt() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.ini");
        assert_eq!(Settings::load(&file), Settings::default());
        let s = Settings {
            theme: ThemeChoice::Dark,
            unit: Unit::GB,
            metric: Metric::Files,
            split: 0.5,
            donut: false,
            keep_history: false,
            dup_min: 77,
            excludes: vec!["*.tmp".into(), "C:\\ملفات".into()],
            view: View::Ages,
            position: Some((-5, 40)),
            size: (900, 700),
            maximized: true,
        };
        s.save(&file).unwrap();
        assert_eq!(Settings::load(&file), s);
        std::fs::write(&file, "theme=9\nunit=x\nsplit=99999\nw=1\ndupmin=0\nrubbish\n=\nx=5\nview=2\r\n\u{0}").unwrap();
        let bad = Settings::load(&file);
        assert_eq!((bad.theme, bad.unit, bad.split, bad.size.0), (ThemeChoice::System, Unit::Auto, 0.8, 600));
        assert_eq!((bad.dup_min, bad.position, bad.view), (1, None, View::Details));
    }
}
