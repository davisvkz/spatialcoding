//! The per-frame poll: what background work finished since the last frame,
//! handed to its owner in an order that matters.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::state::AppState;

use super::changes::comparison_input;
use super::edges::apply_dependency_edges;
use super::open::open_files;

/// Hands the language servers' answers to the LSP tab and the dependency
/// indexer, and updates the edges when the indexer learned something. Called
/// every frame.
///
/// The order matters:
/// - The settings are followed first, so the steps below see this frame's.
/// - The answers are handed out before Auto Open Matches and the importers
///   look at them, so a graph that arrives opens its files in the same frame.
/// - The Git status comes before the open diff, which reloads in the poll
///   where the status arrives.
/// - The edges are published last, once, with everything the indexer and the
///   comparison learned in this poll (a stale comparison answer is dropped
///   first).
pub fn poll_lsp(state: &mut AppState) {
    follow_lsp_settings(state);
    finish_installs(state);
    hand_out_answers(state);
    auto_open_matches(state);
    crate::importers::finish(state);
    follow_working_tree(state);
    let comparison_changed = take_comparison(state);
    if comparison_changed || state.deps.take_changed() {
        apply_dependency_edges(state);
    }
}

/// The LSP settings the background work follows: the project environment
/// and whether edges wait for a server to finish indexing.
fn follow_lsp_settings(state: &mut AppState) {
    crate::analysis::lsp::environment::sync_enabled(state.settings.lsp.load_project_env);
    state.deps.set_hold_until_ready(state.settings.lsp.wait_for_indexing);
}

/// Language servers whose install finished: start the servers that lacked a
/// command, and say how it went.
fn finish_installs(state: &mut AppState) {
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
}

/// Each language server answer goes to whoever asked: the trace tray, else
/// the LSP tab, else the dependency indexer. Then the indexer asks again the
/// servers that were busy.
fn hand_out_answers(state: &mut AppState) {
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

/// Takes in a Git status that arrived, and asks the open diff again then:
/// the file may have changed.
fn follow_working_tree(state: &mut AppState) {
    let refreshed = state.changes.poll();
    if let Some(diff) = &mut state.diff {
        diff.poll();
        // The Git status was read again: the file may have changed.
        if refreshed && !diff.loader.is_loading() {
            diff.loader.request();
        }
    }
}

/// Takes in a Git comparison answer that arrived. An answer for texts that
/// changed since it was asked is dropped. Returns whether the comparison
/// changed, so the edges are published.
fn take_comparison(state: &mut AppState) -> bool {
    let comparison_changed = state.git_comparison.poll();
    if comparison_changed {
        // Also reject direct in-memory content changes made without a rebuild.
        let signature = comparison_input(state).map(|input| input.signature());
        if signature != state.git_comparison.requested_signature {
            state.git_comparison.invalidate();
        }
    }
    comparison_changed
}
