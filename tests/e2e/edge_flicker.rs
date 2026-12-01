//! Edges that blink while a language server indexes (TASK-66, TASK-134,
//! decision-93): opens this repository with the real `rust-analyzer`, steps
//! frames at 60 Hz and compares the language-server edges after every frame.
//! Nothing is edited meanwhile, so an edge may arrive late but must never
//! leave: before TASK-134 a file's edges came one by one and then all left at
//! once, when a file answered while the server was indexing was asked again,
//! and came back much later (46 dropped in the first minute on this
//! repository). It stops after 60 s, or two seconds after the indexer
//! settles. Ignored by default; run it in release mode:
//!
//! `cargo test --release --test e2e edge_flicker -- --ignored --nocapture`

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use spatialcoding::analysis::dependencies::{LineSpan, LinkEvidence};
use spatialcoding::analysis::lsp::manager::LspManager;
use spatialcoding::edges::edge_store::EdgeChange;
use spatialcoding::state::AppState;

use crate::common::{app, AppExt};

/// An edge by what it shows, not its id: the ids change every time the
/// edges are applied.
type Key = (u64, u64, Option<String>, Option<LineSpan>, Option<LineSpan>);

fn language_server_edges(state: &AppState) -> HashSet<Key> {
    state
        .edge_store
        .all_edges()
        .filter(|edge| edge.evidence == LinkEvidence::LanguageServer && edge.change != EdgeChange::Deleted)
        .map(|edge| (edge.source_node, edge.target_node, edge.label.clone(), edge.source_span, edge.target_span))
        .collect()
}

#[test]
#[ignore = "requires rust-analyzer on PATH; run with --release --ignored --nocapture"]
fn no_edge_is_dropped_and_drawn_again_while_rust_analyzer_indexes() {
    if std::process::Command::new("rust-analyzer").arg("--version").output().is_err() {
        println!("rust-analyzer is not on PATH: nothing to measure");
        return;
    }
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    harness.app_state_mut().lsp.manager = LspManager::default();
    // The edges as they arrive while the server indexes are what is measured.
    harness.app_state_mut().settings.lsp.wait_for_indexing = false;
    harness.state_mut().open_folder(root);
    harness.run();
    let opened = spatialcoding::workspace::open_all_files(harness.app_state_mut()).len();
    println!("opened {opened} files");

    let start = Instant::now();
    let frame_interval = Duration::from_secs_f64(1.0 / 60.0);
    let mut shown: HashSet<Key> = HashSet::new();
    // Edges no longer drawn, with the second they left.
    let mut dropped: HashMap<Key, f64> = HashMap::new();
    let mut blinks: Vec<(Key, f64, f64)> = Vec::new();
    let mut settled_at: Option<Instant> = None;
    while start.elapsed() < Duration::from_secs(60) {
        let frame = Instant::now();
        harness.step();
        let now = start.elapsed().as_secs_f64();
        let state = harness.app_state();
        let current = language_server_edges(state);
        if current != shown {
            let gone = shown.difference(&current).count();
            let new = current.difference(&shown).count();
            let progress = state.deps.progress(&state.lsp.manager);
            let rust = progress.iter().find(|p| p.server == spatialcoding::analysis::lsp::ServerId::Rust);
            println!(
                "{now:6.2} s  {:4} edges (+{new} -{gone})  rust: {:?} {}/{}",
                current.len(),
                rust.and_then(|p| p.status.clone()),
                rust.map_or(0, |p| p.done),
                rust.map_or(0, |p| p.files),
            );
            let name = |id: u64| state.node_store.get_file(id).map(|n| n.path.file_name().unwrap().to_string_lossy().into_owned()).unwrap_or_default();
            for key in shown.difference(&current).take(3) {
                println!("     - {} -> {} {:?} {:?} {:?}", name(key.0), name(key.1), key.2, key.3, key.4);
            }
            for key in shown.difference(&current) {
                dropped.insert(key.clone(), now);
            }
            for key in current.difference(&shown) {
                if let Some(left) = dropped.remove(key) {
                    blinks.push((key.clone(), left, now));
                }
            }
            shown = current;
        }
        if state.deps.is_waiting() {
            settled_at = None;
        } else if settled_at.get_or_insert(frame).elapsed() > Duration::from_secs(2) {
            break;
        }
        std::thread::sleep(frame_interval.saturating_sub(frame.elapsed()));
    }
    println!(
        "{} language-server edges after {:.1} s ({}), {} dropped for good, {} blinks",
        shown.len(),
        start.elapsed().as_secs_f64(),
        if settled_at.is_some() { "settled" } else { "still indexing" },
        dropped.len(),
        blinks.len(),
    );
    for (key, left, back) in blinks.iter().take(10) {
        println!("  blink: {key:?} left at {left:.2} s, back at {back:.2} s");
    }
    assert!(
        dropped.is_empty() && blinks.is_empty(),
        "{} edges were dropped (and {} of them drawn again) while nothing was edited",
        dropped.len() + blinks.len(),
        blinks.len()
    );
}
