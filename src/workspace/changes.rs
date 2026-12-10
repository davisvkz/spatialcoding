//! Git: the comparison drawn on the edges, the working-tree changes, diffs and changed-file actions.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::state::AppState;

use super::edges::{apply_dependency_edges, rebuild_edges};
use super::open::{open_files, remove_nodes};

pub(super) fn comparison_input(state: &AppState) -> Option<crate::git::comparison::GraphInput> {
    let root = state.loaded_dir.clone()?;
    let nodes = &state.node_store.file_nodes;
    let open = state.deps.open_files(nodes.values().map(|n| (n.path.as_path(), n.content.as_str())));
    Some(crate::git::comparison::GraphInput {
        configs: crate::analysis::dependencies::local::working_configs(&root, &open),
        root,
        files: nodes.values().map(|n| (n.path.clone(), n.content.clone())).collect(),
    })
}

/// No Git commands run here: only a canvas snapshot and worker dispatch.
pub fn refresh_git_comparison(state: &mut AppState) {
    use crate::git::repo::{MAX_FILES, MAX_FILE_BYTES, MAX_TOTAL_BYTES};
    let nodes = &state.node_store.file_nodes;
    if nodes.len() > MAX_FILES || nodes.values().any(|n| n.content.len() > MAX_FILE_BYTES)
        || nodes.values().map(|n| n.content.len()).sum::<usize>() > MAX_TOTAL_BYTES {
        invalidate_git_comparison(state);
        state.git_comparison.status = crate::git::comparison::ComparisonStatus::Error("Comparison limits: 512 files, 2 MiB/file, 32 MiB total.".into());
        return;
    }
    rebuild_edges(state);
    if let Some(input) = comparison_input(state) { state.git_comparison.request(input); }
}

pub fn invalidate_git_comparison(state: &mut AppState) {
    state.git_comparison.invalidate();
    apply_dependency_edges(state);
}

/// Asks Git which files of the loaded folder changed; the answer arrives
/// through [`poll_lsp`](super::poll_lsp). `now` is the app time, for the periodic refresh.
pub fn refresh_working_tree_changes(state: &mut AppState, now: f64) {
    state.folder_files_cache.replace(None);
    if let Some(root) = state.loaded_dir.clone() {
        state.changes.request(&root, now);
    }
}

/// Opens the diff window for `path` (a file against Git HEAD).
pub fn open_diff(state: &mut AppState, path: PathBuf) {
    let mut view = crate::ui::diff_view::DiffViewState::open(path);
    view.mode = state.settings.diff.mode;
    state.diff = Some(view);
}

/// Opens the diff window for `path` between two commits.
pub fn open_diff_between(state: &mut AppState, path: PathBuf, from: String, to: String) {
    state.diff = Some(crate::ui::diff_view::DiffViewState::open_between(
        path,
        from,
        to,
        state.settings.diff.context,
        state.settings.diff.mode,
    ));
}

/// Opens the diff of the primary selected file node, when there is one.
pub fn open_diff_of_selection(state: &mut AppState) {
    let path = state.selection.primary.and_then(|id| state.node_store.get_file(id)).map(|n| n.path.clone());
    if let Some(path) = path {
        open_diff(state, path);
    }
}

/// Changed files of the loaded folder that are not on the canvas yet.
pub fn unopened_changed_files(state: &AppState) -> Vec<PathBuf> {
    let Some(root) = state.loaded_dir.as_deref() else {
        return Vec::new();
    };
    let open: HashSet<&Path> = state.node_store.file_nodes.values().map(|n| n.path.as_path()).collect();
    let mut paths: Vec<PathBuf> = state
        .changes
        .paths()
        .filter(|p| p.starts_with(root) && p.is_file() && !open.contains(p.as_path()))
        .cloned()
        .collect();
    paths.sort();
    paths
}

/// Opens every changed file of the folder. Returns the new node ids.
pub fn open_changed_files(state: &mut AppState) -> Vec<u64> {
    let paths = unopened_changed_files(state);
    open_files(state, &paths)
}

/// File nodes whose file has no change against Git HEAD.
pub fn unchanged_nodes(state: &AppState) -> Vec<u64> {
    if !state.changes.is_known() {
        return Vec::new();
    }
    let mut ids: Vec<u64> = state
        .node_store
        .file_nodes
        .values()
        .filter(|n| !state.changes.is_changed(&n.path))
        .map(|n| n.id)
        .collect();
    ids.sort();
    ids
}

/// Removes the file nodes without changes.
pub fn close_unchanged_files(state: &mut AppState) {
    let ids = unchanged_nodes(state);
    remove_nodes(state, &ids);
}
