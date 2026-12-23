//! Looks up what each item of a scan was in an older scan of the same folder.
use std::collections::HashMap;
use std::sync::Arc;

use super::analysis::Metric;
use super::scan::Scan;

pub struct Comparison {
    now: Arc<Scan>,
    before: Arc<Scan>,
    found: HashMap<u32, Option<u32>>,
}

impl Comparison {
    pub fn new(now: Arc<Scan>, before: Arc<Scan>) -> Self {
        Comparison { now, before, found: HashMap::from([(0, Some(0))]) }
    }

    pub fn before(&self) -> &Arc<Scan> {
        &self.before
    }

    /// The same item in the older scan. None when it is new.
    pub fn old(&mut self, node: u32) -> Option<u32> {
        let (a, b) = (self.now.store(), self.before.store());
        let unknown: Vec<u32> = a.up(node).take_while(|n| !self.found.contains_key(n)).collect();
        for n in unknown.into_iter().rev() {
            let parent = self.found.get(&a.parent(n)).copied().flatten();
            self.found.insert(n, parent.and_then(|p| b.find_child(p, a.name(n))));
        }
        self.found.get(&node).copied().flatten()
    }

    pub fn delta(&mut self, node: u32, m: Metric) -> i64 {
        let old = self.old(node).map_or(0, |o| m.of(self.before.store(), o));
        m.of(self.now.store(), node) as i64 - old as i64
    }
}
