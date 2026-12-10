//! The files of the loaded folder, and the import index built from them.

use std::path::PathBuf;

use crate::fs::loader::load_directory_filtered;
use crate::fs::tree::TreeNode;
use crate::state::AppState;

pub(super) fn collect_files(node: &TreeNode, out: &mut Vec<PathBuf>) {
    match node {
        TreeNode::File { path, .. } => out.push(path.clone()),
        TreeNode::Dir { children, .. } => {
            for child in children {
                collect_files(child, out);
            }
        }
    }
}

/// Paths of the files of the loaded folder, as the file tree lists them.
/// Read once and cached until the folder or the Git change set refreshes.
pub fn folder_text_files(state: &AppState) -> std::rc::Rc<Vec<PathBuf>> {
    if let Some(cached) = state.folder_files_cache.borrow().as_ref() {
        return cached.clone();
    }
    let paths = std::rc::Rc::new(folder_files(state, &state.ignore_set()));
    *state.folder_files_cache.borrow_mut() = Some(paths.clone());
    paths
}

/// The folder's files as an index for local import resolution, built from
/// [`folder_text_files`] and kept for as long as that list is the same one.
pub fn workspace_index(state: &AppState) -> std::sync::Arc<crate::analysis::dependencies::WorkspaceIndex> {
    let files = folder_text_files(state);
    if let Some((list, index)) = state.workspace_index_cache.borrow().as_ref()
        && std::rc::Rc::ptr_eq(list, &files)
    {
        return index.clone();
    }
    let index = std::sync::Arc::new(crate::analysis::dependencies::WorkspaceIndex::new(&files));
    *state.workspace_index_cache.borrow_mut() = Some((files, index.clone()));
    index
}

/// The files of the loaded folder with the ignore list not applied (the Search
/// panel's `Ignored` filter); read each time, never cached.
pub fn folder_text_files_unfiltered(state: &AppState) -> Vec<PathBuf> {
    folder_files(state, &crate::fs::ignore::IgnoreSet::default())
}

/// The files of the loaded folder that `ignore` lets through, as the file
/// tree lists them; none when no folder is loaded or it cannot be read.
fn folder_files(state: &AppState, ignore: &crate::fs::ignore::IgnoreSet) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = state.loaded_dir.as_deref()
        && let Ok(tree) = load_directory_filtered(dir, dir, state.settings.show_dot_folders, ignore)
    {
        collect_files(&tree, &mut paths);
    }
    paths
}
