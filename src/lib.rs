//! The parts of Swarf that do not draw anything: scanning, the tree, the map of squares,
//! duplicates and the rules about what may never be deleted.

pub mod dupes;
pub mod fmt;
pub mod guard;
pub mod kinds;
pub mod map;
#[cfg(windows)]
pub mod recycle;
pub mod scan;
pub mod tree;
