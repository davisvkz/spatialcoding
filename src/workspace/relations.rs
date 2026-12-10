//! The relations between constructs, worked out in the frame or on a worker thread.

use std::collections::{HashMap, HashSet};

use crate::state::AppState;

/// Reads the relations between constructs from the edges, again only when the
/// edges or the text of a file have changed since the last time. Reading the
/// constructs of a project takes a while, so the app only asks for it at the
/// semantic levels, where the wires and the context bar use it.
pub fn refresh_relations(state: &mut AppState) {
    let stamp = relations_stamp(state);
    if state.relations_stamp == Some(stamp) {
        return;
    }
    let span = tracing::debug_span!("refresh_relations", edges = state.edge_store.len(), relations = tracing::field::Empty).entered();
    let root = state.loaded_dir.clone();
    // The files the edges mention, read several at a time.
    let mentioned: HashSet<u64> = state.edge_store.relation_edges().flat_map(|e| [e.source_node, e.target_node]).collect();
    let jobs: Vec<crate::model::Job<'_>> = mentioned
        .iter()
        .filter_map(|&id| state.node_store.get_file(id))
        .map(|node| crate::model::Job { id: node.id, hash: node.content_hash, path: &node.path, text: &node.content })
        .collect();
    state.constructs.fill(&jobs, root.as_deref());
    let files: HashMap<u64, _> = mentioned.iter().filter_map(|&id| state.constructs.read(id).map(|c| (id, c))).collect();
    let nodes = &state.node_store;
    state.constructs.retain(|id| nodes.get_file(id).is_some());
    state.relations = crate::analysis::relations::RelationIndex::build(state.edge_store.relation_edges(), &|id| files.get(&id).cloned());
    state.relations_stamp = Some(stamp);
    span.record("relations", state.relations.len());
}

/// What `state.relations` would be built from now: the edge revision and a
/// fingerprint of the open files' texts.
fn relations_stamp(state: &AppState) -> (u64, u64) {
    let fingerprint = state
        .node_store
        .file_nodes
        .values()
        .fold(0u64, |acc, node| acc ^ node.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ node.content_hash.rotate_left(17));
    (state.edge_store.revision(), fingerprint)
}

/// The relations being worked out on a worker thread.
pub struct RelationsJob {
    stamp: (u64, u64),
    receiver: std::sync::mpsc::Receiver<RelationsDone>,
}

struct RelationsDone {
    /// Constructs read for files the cache did not have: id, text hash, constructs.
    read: Vec<(u64, u64, std::sync::Arc<crate::model::FileConstructs>)>,
    relations: crate::analysis::relations::RelationIndex,
}

/// [`refresh_relations`] for the frame: the constructs the cache lacks are
/// read and the index is built on a worker thread, and the frame only takes
/// the result in. Until it arrives, `state.relations` stays what it was. The
/// first time a folder's files are open the constructs of all of them are
/// read, which takes about half a second in a release build; while a folder
/// is indexed the edges change on many frames and each change rebuilds the
/// index. `repaint` is woken when the worker is done. Returns whether a
/// worker is still running, for the caller to check back.
pub fn refresh_relations_in_background(state: &mut AppState, repaint: Option<egui::Context>) -> bool {
    if let Some(job) = &state.relations_job {
        match job.receiver.try_recv() {
            Ok(done) => {
                let stamp = job.stamp;
                state.relations_job = None;
                for (id, hash, constructs) in done.read {
                    // A file whose text changed meanwhile is read again later.
                    if state.node_store.get_file(id).is_some_and(|node| node.content_hash == hash) {
                        state.constructs.insert(id, hash, constructs);
                    }
                }
                let nodes = &state.node_store;
                state.constructs.retain(|id| nodes.get_file(id).is_some());
                state.relations = done.relations;
                state.relations_stamp = Some(stamp);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                crate::telemetry::worker_lost("relations");
                state.relations_job = None;
            }
        }
    }
    let stamp = relations_stamp(state);
    if state.relations_stamp == Some(stamp) {
        return false;
    }
    let root = state.loaded_dir.clone();
    let mentioned: HashSet<u64> = state.edge_store.relation_edges().flat_map(|e| [e.source_node, e.target_node]).collect();
    let mut known = HashMap::new();
    let mut missing = Vec::new();
    for node in mentioned.iter().filter_map(|&id| state.node_store.get_file(id)) {
        match state.constructs.current(node.id, node.content_hash) {
            Some(constructs) => {
                known.insert(node.id, constructs);
            }
            None => {
                let relative = root.as_deref().and_then(|root| node.path.strip_prefix(root).ok()).unwrap_or(&node.path);
                missing.push((node.id, node.content_hash, relative.to_path_buf(), node.content.clone()));
            }
        }
    }
    let edges: Vec<crate::edges::edge_store::Edge> = state.edge_store.relation_edges().cloned().collect();
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("relations".into()).spawn(move || {
        use rayon::prelude::*;
        let span = tracing::debug_span!(
            "refresh_relations",
            edges = edges.len(),
            read = missing.len(),
            relations = tracing::field::Empty
        )
        .entered();
        let read: Vec<_> = {
            let _read = (!missing.is_empty()).then(|| tracing::debug_span!("read constructs", files = missing.len()).entered());
            missing
                .into_par_iter()
                .map(|(id, hash, relative, text)| (id, hash, std::sync::Arc::new(crate::model::FileConstructs::new(&relative, &text))))
                .collect()
        };
        for (id, _, constructs) in &read {
            known.insert(*id, constructs.clone());
        }
        let relations = crate::analysis::relations::RelationIndex::build(&edges, &|id| known.get(&id).cloned());
        span.record("relations", relations.len());
        drop(span);
        if sender.send(RelationsDone { read, relations }).is_ok()
            && let Some(repaint) = repaint
        {
            repaint.request_repaint();
        }
    });
    match spawned {
        Ok(_) => {
            state.relations_job = Some(RelationsJob { stamp, receiver });
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "no relations worker; building on the UI thread");
            refresh_relations(state);
            false
        }
    }
}
