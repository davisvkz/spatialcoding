//! The dependency edges: local imports, the language servers' answers and the per-frame poll.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::state::AppState;

use super::changes::comparison_input;
use super::folder_files::workspace_index;
use super::open::open_files;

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
/// New edges arrive through [`poll_lsp`].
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

/// Hands the language servers' answers to the LSP tab and the dependency
/// indexer, and updates the edges when the indexer learned something. Called
/// every frame.
pub fn poll_lsp(state: &mut AppState) {
    crate::analysis::lsp::environment::sync_enabled(state.settings.lsp.load_project_env);
    state.deps.set_hold_until_ready(state.settings.lsp.wait_for_indexing);
    for (server, result) in state.lsp.installer.take_finished() {
        match result {
            Ok(()) => {
                // Servers that failed to start for lack of a command start now.
                state.lsp.manager.restart_servers();
                state.lsp.retry_failed_symbols();
                crate::ui::toast::push(state, format!("{} language server installed", server.name()));
            }
            Err(e) => crate::ui::toast::push(
                state,
                format!("Could not install the {} language server: {e}", server.name()),
            ),
        }
    }
    let part = crate::probe::scope("lsp: answers");
    for (id, response) in state.lsp.manager.poll() {
        // What the trace tray asked about the construct it is reading.
        let Some(response) = state.reach.receive(id, response) else { continue };
        if let Some(response) = state.lsp.receive(id, response) {
            state.deps.receive(&mut state.lsp.manager, id, response);
        }
    }
    drop(part);
    let part = crate::probe::scope("deps: tick");
    state.deps.tick(&mut state.lsp.manager);
    drop(part);
    auto_open_matches(state);
    crate::importers::finish(state);
    let refreshed = state.changes.poll();
    if let Some(diff) = &mut state.diff {
        diff.poll();
        // The Git status was read again: the file may have changed.
        if refreshed && !diff.loader.is_loading() {
            diff.loader.request();
        }
    }
    let comparison_changed = state.git_comparison.poll();
    if comparison_changed {
        // Also reject direct in-memory content changes made without a rebuild.
        let signature = comparison_input(state).map(|input| input.signature());
        if signature != state.git_comparison.requested_signature {
            state.git_comparison.invalidate();
        }
    }
    if comparison_changed || state.deps.take_changed() {
        apply_dependency_edges(state);
    }
}

/// LSP "Auto Open Matches": once the graph of a pinned symbol arrives, open
/// the files holding its results (at most Max files), once per answer. A
/// hover preview opens nothing; a click that keeps it does.
fn auto_open_matches(state: &mut AppState) {
    let paths = state.lsp.pins.take_auto_open_files();
    if paths.is_empty() || !state.settings.lsp.auto_open_matches {
        return;
    }
    let max = state.settings.lsp.max_files.max(1);
    let open: HashSet<PathBuf> = state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| !open.contains(p) && p.is_file()).take(max).collect();
    if !paths.is_empty() {
        open_files(state, &paths);
    }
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
