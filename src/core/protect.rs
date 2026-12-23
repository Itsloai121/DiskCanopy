//! Which paths may never be deleted from the app.
use super::text::same_ignoring_case;

pub struct Protected {
    /// These folders and everything that contains one of them.
    pub folders: Vec<Vec<u8>>,
    /// Everything inside these as well.
    pub whole: Vec<Vec<u8>>,
    /// Exceptions inside `whole`: what they contain may go, they themselves may not.
    pub except: Vec<Vec<u8>>,
    pub sep: u8,
}

impl Protected {
    fn same(&self, a: &[u8], b: &[u8]) -> bool {
        same_ignoring_case(a, b)
    }

    fn within(&self, path: &[u8], dir: &[u8]) -> bool {
        let dir = dir.strip_suffix(&[self.sep]).unwrap_or(dir);
        path.len() > dir.len() + 1 && path[dir.len()] == self.sep && self.same(&path[..dir.len()], dir)
    }

    pub fn has(&self, path: &[u8]) -> bool {
        let path = path.strip_suffix(&[self.sep]).unwrap_or(path);
        let is_root = path.is_empty() || (self.sep == b'\\' && path.len() <= 2);
        // Such a path means a different place than it seems to.
        let twisted = path.split(|c| *c == self.sep).any(|part| part == b"." || part == b"..");
        is_root
            || twisted
            || self.folders.iter().chain(&self.whole).chain(&self.except).filter(|f| !f.is_empty()).any(|f| {
                let f = f.strip_suffix(&[self.sep]).unwrap_or(f);
                self.same(f, path) || self.within(f, path)
            })
            || (self.whole.iter().filter(|w| !w.is_empty()).any(|w| self.within(path, w))
                && !self.except.iter().filter(|e| !e.is_empty()).any(|e| self.within(path, e)))
    }
}
