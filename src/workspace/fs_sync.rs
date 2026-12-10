//! Applying what the file watcher saw to the open files.

use std::path::PathBuf;

use crate::fs::loader::read_file_content;
use crate::state::AppState;

use super::edges::{rebuild_edges, refresh_local_links};
use super::open::{find_file_node, remove_nodes};

/// What [`apply_fs_changes`] did, for the parts of the app that cache more.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FsApplied {
    /// Open files whose text was replaced.
    pub reloaded: Vec<PathBuf>,
    /// Files or folders appeared or vanished: the file tree must be read again.
    pub tree_stale: bool,
}

/// Makes the canvas follow the disk: open files whose text changed are read
/// again in place, open files that were deleted (or sit in a deleted folder)
/// are closed, and the Git status is asked again. The edges are rebuilt once
/// when any text changed.
pub fn apply_fs_changes(state: &mut AppState, batch: &crate::fs::watcher::WatchBatch) -> FsApplied {
    let mut applied = FsApplied::default();
    if batch.is_empty() {
        return applied;
    }
    let mut grew_or_shrank = false;
    // The folder's files changed: the list local imports resolve against must
    // be read again before anything below uses it.
    state.folder_files_cache.replace(None);
    // A save through a temp file shows up as a created path.
    for path in batch.modified.iter().chain(&batch.created) {
        let Some(id) = find_file_node(state, path) else { continue };
        let Ok(content) = read_file_content(path) else { continue };
        let lines_before = state.node_store.get_file(id).map(|n| n.line_count);
        if state.node_store.replace_content(id, content) {
            state.top_level_highlights.remove(&id);
            grew_or_shrank |= lines_before != state.node_store.get_file(id).map(|n| n.line_count);
            applied.reloaded.push(path.clone());
        }
    }
    let gone: Vec<u64> = state
        .node_store
        .file_nodes
        .values()
        .filter(|n| batch.removed.iter().any(|r| n.path == *r || n.path.starts_with(r)))
        .map(|n| n.id)
        .collect();
    if !gone.is_empty() {
        remove_nodes(state, &gone);
    }
    let config_changed = batch.modified.iter().chain(&batch.created).chain(&batch.removed)
        .any(|path| path.file_name().and_then(|n| n.to_str()).is_some_and(crate::analysis::dependencies::local::is_config_name));
    applied.tree_stale = !batch.created.is_empty() || !batch.removed.is_empty();
    if applied.tree_stale {
        // The remembered links answered for the files that existed then.
        state.deps.forget_local_analyses();
    }
    if !applied.reloaded.is_empty() || config_changed {
        if grew_or_shrank {
            state.layout_dirty = true;
        }
        rebuild_edges(state);
    } else if applied.tree_stale {
        // A file appeared or vanished: what an import resolves to may have
        // changed, though no open text did. Only the local links need it.
        refresh_local_links(state);
    }
    // Ask Git again as soon as no request is running.
    state.changes.requested_at = None;
    applied
}
