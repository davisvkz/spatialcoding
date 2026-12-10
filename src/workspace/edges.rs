//! The dependency edges: local imports and the language servers' answers, published to the edge store.

use std::collections::HashMap;
use std::path::Path;

use crate::state::AppState;

use super::folder_files::workspace_index;

/// Analyses the local imports of the open files again, against the folder's
/// current files, and redraws the edges. The language servers are not asked.
pub fn refresh_local_links(state: &mut AppState) {
    let Some(root) = state.loaded_dir.clone() else {
        return;
    };
    let index = workspace_index(state);
    state.deps.set_workspace_index(index);
    let files: Vec<(&Path, &str)> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| (n.path.as_path(), n.content.as_str()))
        .collect();
    state.deps.refresh_local_snapshot(&root, &files);
    apply_dependency_edges(state);
}

/// Hands the open file nodes to the dependency indexer, which asks their
/// language servers in the background, and redraws the edges known so far.
/// New edges arrive through [`poll_lsp`](super::poll_lsp).
#[tracing::instrument(level = "debug", skip_all, fields(files = state.node_store.file_nodes.len()))]
pub fn rebuild_edges(state: &mut AppState) {
    profiling::function_scope!();
    state.git_comparison.invalidate();
    let Some(root) = state.loaded_dir.clone() else {
        return;
    };
    let index = workspace_index(state);
    state.deps.set_workspace_index(index);
    let files: Vec<(&Path, &str)> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| (n.path.as_path(), n.content.as_str()))
        .collect();
    state.deps.rebuild(&mut state.lsp.manager, &root, &files);
    apply_dependency_edges(state);
}

/// Replaces the edges with one per link the indexer knows between open files.
/// Classifies each link as Direct / ReExport / Barrel for the v2-aligned
/// Dependency Edges panel.
#[tracing::instrument(level = "debug", skip_all, fields(edges = tracing::field::Empty))]
pub(super) fn apply_dependency_edges(state: &mut AppState) {
    use crate::edges::edge_store::NameSpan;

    // Explicit and polled refreshes both publish the latest indexer state.
    state.deps.take_changed();
    let _whole = crate::probe::scope("apply_dependency_edges");
    let part = crate::probe::scope("deps: open files");
    let nodes = &state.node_store.file_nodes;
    let open = state.deps.open_files(nodes.values().map(|n| (n.path.as_path(), n.content.as_str())));
    let ids: HashMap<&Path, u64> = nodes.values().map(|n| (n.path.as_path(), n.id)).collect();
    drop(part);

    let part = crate::probe::scope("deps: links");
    let mut links = state.deps.links(&open);
    drop(part);
    let _part = crate::probe::scope("deps: edge store");
    let mut changes: Vec<_> = links.iter().map(|l| state.git_comparison.diff.as_ref().map(|d| d.state_for(l)).unwrap_or_default()).collect();
    // The kind of each link was decided by the local analysis; links that no
    // longer exist (a Git comparison) keep the one they had in the baseline.
    let mut kinds: Vec<_> = links.iter().map(|link| link.kind).collect();
    if let Some(diff) = &state.git_comparison.diff {
        changes.extend(diff.deleted.iter().map(|_| crate::edges::edge_store::EdgeChange::Deleted));
        kinds.extend(diff.deleted.iter().map(|link| link.kind));
        links.extend(diff.deleted.iter().cloned());
    }

    state.edge_store.clear();
    for ((link, kind), change) in links.into_iter().zip(kinds).zip(changes) {
        if let (Some(&src), Some(&tgt)) = (ids.get(link.source.as_path()), ids.get(link.target.as_path())) {
            let deleted = change == crate::edges::edge_store::EdgeChange::Deleted;
            let name_span = link.name_span.filter(|_| !deleted).map(|(line, start, end)| NameSpan {
                line,
                start_byte: start,
                end_byte: end,
            });
            let source_name_span = link.source_name_span.filter(|_| !deleted).map(|(line, start_byte, end_byte)| NameSpan {
                line, start_byte, end_byte,
            });
            let id = state.edge_store.add_full(
                src,
                tgt,
                Some(link.label),
                link.source_label,
                (!deleted).then_some(link.usage),
                (!deleted).then_some(link.definition),
                name_span,
                source_name_span,
                kind,
            );
            state.edge_store.set_relationship(id, link.relationship);
            state.edge_store.set_evidence(id, link.evidence);
            state.edge_store.set_change(id, change);
        }
    }
    tracing::Span::current().record("edges", state.edge_store.len());
}
