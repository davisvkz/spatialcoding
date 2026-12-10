//! Following import links from the selection.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::state::AppState;

use super::open::open_files;

/// Which way to follow import links from the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportDirection {
    /// Files whose imports resolve to a selected file.
    Importers,
    /// Files a selected file imports.
    Imported,
}

/// Files of the folder linked to the selected file nodes by an import that
/// resolves locally (decision-27's syntax evidence), not open yet. The
/// folder's links are kept between calls (`crate::folder_imports`); the first
/// call for a folder waits for them.
pub fn import_neighbours(state: &AppState, direction: ImportDirection) -> Vec<PathBuf> {
    neighbours_with(state, direction, |s| Some(crate::folder_imports::import_links(s))).unwrap_or_default()
}

/// [`import_neighbours`] for what is drawn every frame: `None` while the
/// folder's links are worked out for the first time, instead of waiting.
pub fn import_neighbours_if_ready(state: &AppState, direction: ImportDirection) -> Option<Vec<PathBuf>> {
    neighbours_with(state, direction, crate::folder_imports::import_links_if_ready)
}

fn neighbours_with<L>(state: &AppState, direction: ImportDirection, links: L) -> Option<Vec<PathBuf>>
where
    L: FnOnce(&AppState) -> Option<crate::folder_imports::ImportLinks>,
{
    let selected: HashSet<&Path> = state
        .selection
        .selected_ids()
        .filter_map(|id| state.node_store.get_file(id))
        .map(|n| n.path.as_path())
        .collect();
    if selected.is_empty() || state.loaded_dir.is_none() {
        return Some(Vec::new());
    }
    let links = links(state)?;
    let opened: HashSet<&Path> = state.node_store.file_nodes.values().map(|n| n.path.as_path()).collect();
    let mut out: Vec<PathBuf> = links
        .iter()
        .filter_map(|(source, target)| match direction {
            ImportDirection::Importers => selected.contains(target.as_path()).then_some(source),
            ImportDirection::Imported => selected.contains(source.as_path()).then_some(target),
        })
        .filter(|p| !opened.contains(p.as_path()))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    Some(out)
}

/// Opens the files linked to the selection in `direction`.
pub fn open_import_neighbours(state: &mut AppState, direction: ImportDirection) -> Vec<u64> {
    let paths = import_neighbours(state, direction);
    open_files(state, &paths)
}
