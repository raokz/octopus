//! Pure model of disks, edits, rules and operations.

pub mod disk;
pub mod draft;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod size;
