//! Finding files and folders by name, size, age and kind.
use regex::bytes::{Regex, RegexBuilder};

use super::Cancel;
use super::store::Store;
use super::text::{contains_ignoring_case, lower, parse_age, parse_size, show, split_list, unix_now, wildcard_match};

pub struct Query {
    patterns: Vec<Pattern>,
    pub min_size: u64,
    pub max_size: u64,
    pub changed_after: u32,
    pub changed_before: u32,
    pub files: bool,
    pub folders: bool,
}

enum Pattern {
    Part(String),
    Wild(String),
    Regex(Regex),
}

impl Pattern {
    fn matches(&self, name: &[u8]) -> bool {
        match self {
            Pattern::Part(p) => contains_ignoring_case(&show(name), p),
            Pattern::Wild(p) => wildcard_match(p, &show(name)),
            Pattern::Regex(r) => r.is_match(name),
        }
    }
}

impl Query {
    /// Understands plain text, `*.mp4; *.mkv`, `/regex/`, and words such as `size:>100mb size:<1gb
    /// older:1y newer:7d type:file ext:zip,rar`. The error is meant for the user.
    pub fn parse(text: &str) -> Result<Query, String> {
        let text = text.trim();
        let mut q = Query {
            patterns: Vec::new(),
            min_size: 0,
            max_size: u64::MAX,
            changed_after: 0,
            changed_before: u32::MAX,
            files: true,
            folders: true,
        };
        if let Some(re) = text.strip_prefix('/').and_then(|t| t.strip_suffix('/')).filter(|t| !t.is_empty()) {
            let built = RegexBuilder::new(re).case_insensitive(true).size_limit(4 << 20).build();
            q.patterns.push(Pattern::Regex(built.map_err(|e| match e {
                regex::Error::CompiledTooBig(_) => "That regular expression is too complex.",
                _ => "That regular expression is not valid.",
            })?));
            return Ok(q);
        }
        let now = unix_now();
        let mut words = Vec::new();
        let mut names = String::new();
        for word in split_list(text, ' ') {
            let (key, value) = word.split_once(':').map_or((String::new(), ""), |(k, v)| (lower(k), v));
            let understood = match key.as_str() {
                "size" => {
                    let below = value.starts_with('<');
                    parse_size(value.trim_start_matches(['<', '>'])).map(|v| {
                        *(if below { &mut q.max_size } else { &mut q.min_size }) = v;
                    })
                }
                "older" => parse_age(value).map(|a| q.changed_before = now.saturating_sub(a)),
                "newer" => parse_age(value).map(|a| q.changed_after = now.saturating_sub(a)),
                "type" => match lower(value).as_str() {
                    "file" | "files" => {
                        q.folders = false;
                        Some(())
                    }
                    "folder" | "folders" => {
                        q.files = false;
                        Some(())
                    }
                    _ => None,
                },
                "ext" => {
                    q.folders = false;
                    for e in split_list(value, ',') {
                        names += &format!("*.{};", e.trim_start_matches('.'));
                    }
                    Some(())
                }
                _ => {
                    words.push(word.clone());
                    Some(())
                }
            };
            understood.ok_or_else(|| format!("Could not read “{word}”. Try size:>100mb, older:1y or type:file."))?;
        }
        names += &words.join(" ");
        q.patterns = split_list(&lower(&names), ';')
            .into_iter()
            .map(|p| if p.contains(['*', '?']) { Pattern::Wild(p) } else { Pattern::Part(p) })
            .collect();
        Ok(q)
    }

    fn matches(&self, s: &Store, i: u32) -> bool {
        if !(if s.is_dir(i) { self.folders } else { self.files }) {
            return false;
        }
        let (size, changed) = (s.size(i), s.mtime(i));
        (self.min_size..=self.max_size).contains(&size)
            && (self.changed_after..=self.changed_before).contains(&changed)
            && (self.patterns.is_empty() || self.patterns.iter().any(|p| p.matches(s.name(i))))
    }
}

/// Everything below `dir` that matches. None when cancelled.
pub fn search(s: &Store, dir: u32, q: &Query, cancel: Cancel) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    let mut tick = 0u32;
    let finished = s.walk(dir, |i| {
        tick = tick.wrapping_add(1);
        if tick & 0x1FFF == 0 && cancel() {
            return false;
        }
        if i != dir && q.matches(s, i) {
            out.push(i);
        }
        true
    });
    finished.then_some(out)
}
