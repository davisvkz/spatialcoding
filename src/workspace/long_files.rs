//! Collapsing long files and expanding them again.

use crate::state::AppState;

/// Expands one collapsed long file (a click on its "Long file" row).
pub fn expand_file(state: &mut AppState, id: u64) {
    if let Some(node) = state.node_store.get_file_mut(id)
        && node.collapsed
    {
        node.collapsed = false;
        state.layout_dirty = true;
    }
}

/// Collapses `node` to its first `max_lines` lines when it is longer and
/// the setting is on, and expands it otherwise. Returns whether what the node
/// shows changed.
pub(super) fn collapse_if_long(node: &mut crate::nodes::file_node::FileNode, collapse_long: bool, max_lines: usize) -> bool {
    let long = collapse_long && node.line_count > max_lines;
    let before = (node.collapsed, node.code_lines());
    node.collapsed = long;
    if long {
        node.shown_lines = max_lines;
    }
    before != (node.collapsed, node.code_lines())
}

/// File nodes › Long Files, applied to the files that are already open: the
/// ones longer than Max lines collapse to their first lines and the Long file
/// row, the others expand. Called when the switch or Max lines changes, so a
/// file the user expanded by hand stays expanded until then.
pub fn apply_long_file_setting(state: &mut AppState) {
    let (collapse_long, max_lines) = (state.settings.files.collapse_long, state.settings.files.long_max_lines);
    let mut changed = false;
    for node in state.node_store.file_nodes.values_mut() {
        changed |= collapse_if_long(node, collapse_long, max_lines);
    }
    if changed {
        state.layout_dirty = true;
    }
}

/// File nodes collapsed by "Collapse long files" (or by hand).
pub fn collapsed_files(state: &AppState) -> usize {
    state.node_store.file_nodes.values().filter(|n| n.collapsed).count()
}

/// "Expand all N collapsed files".
pub fn expand_all_files(state: &mut AppState) {
    for node in state.node_store.file_nodes.values_mut() {
        node.collapsed = false;
    }
    state.layout_dirty = true;
}
