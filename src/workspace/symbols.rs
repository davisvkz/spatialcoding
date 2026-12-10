//! The top-level symbols of the selected files: highlights, pins and counts.

use std::path::Path;

use crate::state::AppState;

/// Line ranges (0-based, inclusive) of the top-level declarations of a
/// file: the syntax root's named children, without comments, and without
/// imports when `skip_imports`.
pub fn top_level_symbols(path: &Path, content: &str, skip_imports: bool) -> Vec<(usize, usize)> {
    let Some(tree) = crate::analysis::cst::parse_cst(path, content) else {
        return Vec::new();
    };
    tree.root
        .children
        .iter()
        .filter(|n| n.named && !n.is_error && !n.kind.contains("comment"))
        .filter(|n| !(skip_imports && is_import_kind(&n.kind)))
        .map(|n| (n.start_line, n.end_line))
        .collect()
}

fn is_import_kind(kind: &str) -> bool {
    matches!(
        kind,
        "use_declaration"
            | "extern_crate_declaration"
            | "import_statement"
            | "import_from_statement"
            | "future_import_statement"
            | "import_declaration"
            | "package_clause"
    )
}

/// File nodes › "Highlight top-level symbols": marks the top-level
/// declarations of the selected files, or clears the marks when they are
/// already shown for exactly this selection.
pub fn toggle_top_level_highlights(state: &mut AppState, ctx: Option<&egui::Context>) {
    let mut ids: Vec<u64> = state.selection.selected_ids().collect();
    ids.sort();
    let mut shown: Vec<u64> = state.top_level_highlights.keys().copied().collect();
    shown.sort();
    if !ids.is_empty() && ids == shown {
        state.top_level_highlights.clear();
        state.lsp.pins.clear();
        return;
    }
    state.top_level_highlights.clear();
    let skip_imports = state.settings.files.skip_imports;
    for id in ids {
        if let Some(node) = state.node_store.get_file(id) {
            let ranges = top_level_symbols(&node.path, &node.content, skip_imports);
            state.top_level_highlights.insert(id, ranges);
        }
    }
    pin_top_level_symbols(state, ctx, skip_imports);
}

/// Pins the top-level symbols of the selected files, one after the other
/// (the reference's Highlight top-level symbols fixes them all).
pub fn pin_top_level_symbols(state: &mut AppState, ctx: Option<&egui::Context>, skip_imports: bool) {
    let mut ids: Vec<u64> = state.selection.selected_ids().collect();
    ids.sort();
    state.lsp.pins.clear();
    for id in ids {
        let Some(node) = state.node_store.get_file(id) else { continue };
        let tokens = crate::analysis::symbol_mapping::top_level_tokens(&node.path, &node.content, skip_imports);
        for token in tokens {
            crate::ui::symbol_pins::pin(ctx, state, id, token.line, token.start, true);
        }
    }
}

/// What the top-level symbols of the selected files say, each part worked
/// out when first asked and kept while the selection (id and text hash of
/// each selected file) and the Skip imports setting stay the same. The File
/// nodes panel and the command palette ask every frame.
#[derive(Debug, Clone, Default)]
pub struct SelectionSymbolsMemo {
    key: (Vec<(u64, u64)>, bool),
    pub(super) count: Option<usize>,
    pub(super) server_can_look: Option<bool>,
}

fn with_selection_memo<R>(
    state: &AppState,
    f: impl FnOnce(&mut SelectionSymbolsMemo, &[&crate::nodes::file_node::FileNode], bool) -> R,
) -> R {
    let skip_imports = state.settings.files.skip_imports;
    let mut files: Vec<&crate::nodes::file_node::FileNode> =
        state.selection.selected_ids().filter_map(|id| state.node_store.get_file(id)).collect();
    files.sort_by_key(|n| n.id);
    let key = (files.iter().map(|n| (n.id, n.content_hash)).collect::<Vec<_>>(), skip_imports);
    let mut cache = state.selection_symbols_cache.borrow_mut();
    if cache.as_ref().is_none_or(|memo| memo.key != key) {
        *cache = Some(SelectionSymbolsMemo { key, ..Default::default() });
    }
    f(cache.as_mut().expect("set above"), &files, skip_imports)
}

/// How many top-level symbols the selected files have, imports left out when
/// Skip imports says so.
pub fn top_level_symbol_count(state: &AppState) -> usize {
    use crate::analysis::symbol_mapping::top_level_tokens;
    with_selection_memo(state, |memo, files, skip_imports| {
        *memo.count.get_or_insert_with(|| {
            files.iter().map(|n| top_level_tokens(&n.path, &n.content, skip_imports).len()).sum()
        })
    })
}

/// Some selected file has a language server and top-level symbols other than
/// imports to ask it about (`importers::open_importers`). Parses the selected
/// files only up to the first that does.
pub fn selection_server_can_look(state: &AppState) -> bool {
    use crate::analysis::symbol_mapping::top_level_tokens;
    with_selection_memo(state, |memo, files, _| {
        *memo.server_can_look.get_or_insert_with(|| {
            files.iter().any(|n| {
                crate::analysis::lsp::server_for(&n.path).is_some()
                    && !top_level_tokens(&n.path, &n.content, true).is_empty()
            })
        })
    })
}
