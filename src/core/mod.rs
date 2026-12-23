//! The engine: scanning, totals, analysis, reports and saved scans. Knows nothing about windows.
pub mod analysis;
pub mod compare;
pub mod dupes;
pub mod history;
pub mod protect;
pub mod report;
pub mod scan;
pub mod search;
pub mod snapshot;
pub mod store;
pub mod text;
pub mod treemap;

/// Asked now and then by long jobs. Returns true when nobody wants the result any more.
pub type Cancel<'a> = &'a (dyn Fn() -> bool + Sync);
