//! DiskCanopy: shows which folders and files use up a disk.
#![deny(unsafe_code)]
#![warn(clippy::undocumented_unsafe_blocks)]

pub mod cli;
pub mod core;
#[allow(unsafe_code)]
pub mod sys;
pub mod ui;
