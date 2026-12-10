//! Opening files on the canvas, and taking them off it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::fs::loader::{load_directory_filtered, read_file_content};
use crate::state::AppState;

use super::edges::{apply_dependency_edges, rebuild_edges};
use super::folder_files::{collect_files, folder_text_files, workspace_index};
use super::long_files::collapse_if_long;

/// Newly opened files are placed on a grid until a layout is applied.
const GRID_COLUMNS: usize = 3;
pub(super) const GRID_STEP: egui::Vec2 = egui::vec2(750.0, 400.0);

/// Opens `path` as a file node, adds it to its folder and rebuilds the
/// dependency edges. Unreadable or binary files become empty nodes.
/// A file already on the canvas is never opened twice: its existing node id is
/// returned instead. Returns the node id.
pub fn open_file(state: &mut AppState, path: &Path) -> u64 {
    if let Some(id) = find_file_node(state, path) {
        return id;
    }
    let content = read_file_content(path).unwrap_or_default();
    let id = add_file_node(state, path, content);
    state.layout_dirty = true;
    rebuild_edges(state);
    id
}

/// Opens each path that is not already on the canvas and rebuilds the edges
/// once. Unreadable and binary files are skipped. Returns the new node ids.
#[tracing::instrument(level = "info", skip_all, fields(asked = paths.len(), opened = tracing::field::Empty))]
pub fn open_files(state: &mut AppState, paths: &[PathBuf]) -> Vec<u64> {
    let mut open: HashSet<PathBuf> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| n.path.clone())
        .collect();
    let folders_before: HashSet<u64> = state.node_store.folder_nodes.keys().copied().collect();
    let mut ids = Vec::new();
    for path in paths {
        if !open.insert(path.clone()) {
            continue;
        }
        match read_file_content(path) {
            Ok(content) => ids.push(add_file_node(state, path, content)),
            Err(e) => tracing::debug!(path = %path.display(), error = %e, "file skipped"),
        }
    }
    if !ids.is_empty() {
        let mut new_folders: Vec<u64> = state
            .node_store
            .folder_nodes
            .keys()
            .copied()
            .filter(|id| !folders_before.contains(id))
            .collect();
        new_folders.sort();
        state.last_opened_folders = new_folders;
        state.layout_dirty = true;
        rebuild_edges(state);
    }
    tracing::Span::current().record("opened", ids.len());
    ids
}

/// Opens many files at once (Open all, a folder scope, folders with
/// changes): like [`open_files`], then the folders it created at the
/// collapse depth start collapsed when "Open with collapsed folders by
/// default" is on.
pub fn open_files_in_bulk(state: &mut AppState, paths: &[PathBuf]) -> Vec<u64> {
    state.last_opened_folders.clear();
    let ids = open_files(state, paths);
    let new_folders = std::mem::take(&mut state.last_opened_folders);
    crate::folder_actions::collapse_new_folders(state, &new_folders, ids.len());
    ids
}

/// Opens every text file of the loaded folder (Ctrl+Shift+O), honoring the
/// same skip rules as the file tree. Returns the new node ids.
pub fn open_all_files(state: &mut AppState) -> Vec<u64> {
    let Some(dir) = state.loaded_dir.clone() else {
        return Vec::new();
    };
    let tree = match load_directory_filtered(&dir, &dir, state.settings.show_dot_folders, &state.ignore_set()) {
        Ok(tree) => tree,
        Err(e) => {
            tracing::error!(dir = %dir.display(), error = %e, "folder not loaded");
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    collect_files(&tree, &mut paths);
    open_files_in_bulk(state, &paths)
}

/// Opens the text files in a Workspace folder and all of its descendants.
pub fn open_folder_on_canvas(state: &mut AppState, dir: &Path) -> Vec<u64> {
    let paths: Vec<PathBuf> = folder_text_files(state)
        .iter()
        .filter(|path| path.starts_with(dir))
        .cloned()
        .collect();
    open_files_in_bulk(state, &paths)
}

/// Closes a folder subtree on the canvas only; nothing is deleted from disk.
pub fn remove_folder_from_canvas(state: &mut AppState, dir: &Path) {
    let ids: Vec<u64> = state.node_store.file_nodes.values()
        .filter(|node| node.path.starts_with(dir))
        .map(|node| node.id)
        .collect();
    remove_nodes(state, &ids);
}

fn add_file_node(state: &mut AppState, path: &Path, content: String) -> u64 {
    let count = state.node_store.file_nodes.len();
    let position = egui::pos2(
        (count % GRID_COLUMNS) as f32 * GRID_STEP.x,
        (count / GRID_COLUMNS) as f32 * GRID_STEP.y,
    );
    let file_id = state.node_store.add_file(path.to_path_buf(), content, position);
    // A file the user placed before comes back where they put it.
    if let Some(pinned) = state.pins.get(path)
        && let Some(node) = state.node_store.get_file_mut(file_id)
    {
        node.position = pinned;
        node.pinned = true;
    }
    let files = &state.settings.files;
    if let Some(node) = state.node_store.get_file_mut(file_id) {
        collapse_if_long(node, files.collapse_long, files.long_max_lines);
    }

    if let Some(parent_dir) = path.parent() {
        let folder_id = find_or_create_folder(state, parent_dir);
        if let Some(folder) = state.node_store.get_folder_mut(folder_id)
            && !folder.children_ids.contains(&file_id)
        {
            folder.children_ids.push(file_id);
        }
        // Directories between the loaded folder and this one get a folder too,
        // so nested boxes show the whole path (v2: `src` ⊃ `analysis` ⊃ `lsp`).
        if let Some(root) = state.loaded_dir.clone() {
            for dir in parent_dir.ancestors().skip(1) {
                if dir == root || !dir.starts_with(&root) {
                    break;
                }
                find_or_create_folder(state, dir);
            }
        }
    }
    file_id
}

fn find_or_create_folder(state: &mut AppState, dir: &Path) -> u64 {
    let existing = state
        .node_store
        .folder_nodes
        .values()
        .find(|folder| folder.path == dir)
        .map(|folder| folder.id);
    existing.unwrap_or_else(|| state.node_store.add_folder(dir.to_path_buf(), 0))
}

/// Removes every node, folder, edge and the selection from the canvas.
pub fn clear_canvas(state: &mut AppState) {
    state.git_comparison.invalidate();
    state.top_level_highlights.clear();
    state.node_store.clear();
    state.deps.clear_local_snapshot();
    state.edge_store.clear();
    state.selection.clear();
}

/// Removes file nodes together with their edges, their folder membership,
/// any folder left empty, and their selection.
pub fn remove_nodes(state: &mut AppState, ids: &[u64]) {
    state.git_comparison.invalidate();
    let removed: HashSet<u64> = ids.iter().copied().collect();
    for &id in ids {
        state.top_level_highlights.remove(&id);
        for edge_id in state.edge_store.edges_for_node(id) {
            state.edge_store.remove(edge_id);
        }
        state.node_store.remove_node(id);
        state.selection.remove_node(id);
    }

    // A folder stays while any open file still lives under it, so the
    // intermediate folders of a nested path survive until it is emptied.
    let remaining: Vec<PathBuf> =
        state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
    let mut empty_folders = Vec::new();
    for folder in state.node_store.folder_nodes.values_mut() {
        folder.children_ids.retain(|child| !removed.contains(child));
        if !remaining.iter().any(|p| p.starts_with(&folder.path)) {
            empty_folders.push(folder.id);
        }
    }
    for id in empty_folders {
        state.node_store.remove_node(id);
    }
    if !ids.is_empty() {
        state.layout_dirty = true;
        if let Some(root) = &state.loaded_dir {
            let index = workspace_index(state);
            state.deps.set_workspace_index(index);
            let files: Vec<_> = state.node_store.file_nodes.values()
                .map(|node| (node.path.as_path(), node.content.as_str()))
                .collect();
            state.deps.refresh_local_snapshot(root, &files);
        } else {
            state.deps.clear_local_snapshot();
        }
    }
    apply_dependency_edges(state);
}

/// The node showing `path`, also when one of the two paths goes through a
/// symlink (language servers report canonical paths).
pub(super) fn find_file_node(state: &AppState, path: &Path) -> Option<u64> {
    let nodes = &state.node_store.file_nodes;
    if let Some(node) = nodes.values().find(|n| n.path == path) {
        return Some(node.id);
    }
    let canonical = std::fs::canonicalize(path).ok()?;
    nodes
        .values()
        .find(|n| std::fs::canonicalize(&n.path).is_ok_and(|p| p == canonical))
        .map(|n| n.id)
}
