//! Canvas actions shared by the UI, keyboard shortcuts and startup options.
//!
//! Everything here works on [`AppState`](crate::state::AppState) only, so it can be tested without a UI.

mod open;
mod editor;
mod notes;
mod layout;
mod relations;
mod navigation;
mod edges;
mod poll;
mod changes;
mod fs_sync;
mod folder_files;
mod imports;
mod symbols;
mod long_files;
#[cfg(test)]
mod tests;

pub use open::*;
pub use editor::*;
pub use notes::*;
pub use layout::*;
pub use relations::*;
pub use navigation::*;
pub use edges::*;
pub use poll::*;
pub use changes::*;
pub use fs_sync::*;
pub use folder_files::*;
pub use imports::*;
pub use symbols::*;
pub use long_files::*;
