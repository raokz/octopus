//! Pure model of disks, edits, rules and operations.

pub mod component;
pub mod config;
pub mod confirm;
pub mod disk;
pub mod draft;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod history;
pub mod names;
pub mod ops;
pub mod plan;
pub mod rules;
pub mod size;
