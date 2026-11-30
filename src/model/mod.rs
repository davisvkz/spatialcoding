//! The model of a project: constructs with a stable identity.
//!
//! Directories, files and the constructs inside them (types, impls, methods,
//! fields…) each get a [`ConstructKey`] derived from the code, so that what is
//! drawn, traced, compared or cited keeps its identity when the project is
//! edited, reopened or looked at in another view.
//!
//! The model knows nothing about the UI: it is built from file texts.

pub mod cache;
pub mod construct;
#[cfg(test)]
mod golden;
pub mod groups;
pub mod hierarchy;
pub mod key;

pub use cache::{ConstructCache, FileConstructs, Job};
pub use construct::{Access, Construct, ConstructKind, Hue, ScopeVariant};
pub use hierarchy::Model;
pub use key::{ConstructKey, Segment};
