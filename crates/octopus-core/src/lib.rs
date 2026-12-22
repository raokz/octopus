//! Pure model of disks, edits, rules and operations.

pub mod confirm;
pub mod disk;
pub mod draft;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod history;
pub mod ops;
pub mod rules;
pub mod size;
