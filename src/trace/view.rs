//! What the tray shows, worked out once.
//!
//! The callers, the members, the ones a relation touches and the call sites
//! are the same from one frame to the next unless the relations, the reading
//! of the closed files, the constructs or the tray itself changed. They are
//! worked out when one of those does and kept until the next time: the tray
//! and the canvas, which marks the same constructs, read what is kept.

use std::sync::Arc;

use super::actions::{self, CanvasTrace};
use super::{CallSite, DirGroup, Direction, Frame, MemberView, Options, Scene, SceneFiles, connected, visible_members};
use crate::state::AppState;

/// The answers the tray and the canvas draw from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worked {
    /// The places of the perspective.
    pub sites: Vec<CallSite>,
    pub callers: Vec<DirGroup>,
    pub dependencies: Vec<DirGroup>,
    pub members: MemberView,
    /// What the canvas marks.
    pub canvas: CanvasTrace,
}

impl Worked {
    pub fn groups(&self, direction: Direction) -> &[DirGroup] {
        match direction {
            Direction::Callers => &self.callers,
            Direction::Dependencies => &self.dependencies,
        }
    }
}

/// What the answers were worked out of: they hold while this is the same.
#[derive(Debug, Clone, PartialEq)]
struct Key {
    /// The edges and the text of the open files the relations were read of.
    relations: Option<(u64, u64)>,
    constructs: u64,
    reading: u64,
    frame: Frame,
    options: Options,
}

#[derive(Debug, Default)]
pub struct TraceView {
    key: Option<Key>,
    files: Arc<SceneFiles>,
    open: usize,
    worked: Option<Arc<Worked>>,
    /// How many times the answers were worked out since the app began: what a
    /// test counts to see that a still frame works nothing out.
    pub count: u64,
}

impl TraceView {
    fn is_fresh(&self, state: &AppState) -> bool {
        let (Some(key), Some(trace)) = (&self.key, &state.trace) else { return false };
        self.worked.is_some()
            && key.relations == state.relations_stamp
            && key.constructs == state.constructs.revision()
            && key.reading == state.reach.installed()
            && key.options == trace.options
            && key.frame == *trace.frame()
    }
}

/// The scene read from the app as it is now, gathering every file.
fn gather(state: &AppState) -> Scene<'_> {
    Scene::new(&state.relations, state.node_store.file_nodes.keys().filter_map(|&id| state.constructs.read(id).map(|constructs| (id, constructs))))
        .with_reading(state.reach.reading())
        .with_nodes(&state.node_store)
}

/// The tray's view of the open files and of the closed ones read so far.
pub fn scene(state: &AppState) -> Scene<'_> {
    let view = &state.trace_view;
    if view.is_fresh(state) {
        return Scene::of(&state.relations, state.reach.reading(), view.files.clone(), view.open).with_nodes(&state.node_store);
    }
    gather(state)
}

fn work_out(state: &AppState, scene: &Scene) -> Option<Worked> {
    profiling::function_scope!();
    let trace = state.trace.as_ref()?;
    let frame = trace.frame();
    let primary = trace.primary();
    let sites = actions::sites(trace, scene);
    let callers = connected(scene, primary, Direction::Callers);
    let dependencies = connected(scene, primary, Direction::Dependencies);
    let members = visible_members(scene, frame, &trace.options);
    let shown = match frame.direction {
        Direction::Callers => &callers,
        Direction::Dependencies => &dependencies,
    };
    let canvas = actions::canvas_of(trace, scene, &sites, &super::rows(shown));
    Some(Worked { sites, callers, dependencies, members, canvas })
}

/// Works the answers out again when what they were read of changed. Called
/// once a frame, before the tray and the canvas are drawn.
pub fn refresh(state: &mut AppState) {
    let Some(trace) = &state.trace else {
        if state.trace_view.key.is_some() || state.trace_view.worked.is_some() {
            let count = state.trace_view.count;
            state.trace_view = TraceView { count, ..TraceView::default() };
        }
        return;
    };
    if state.trace_view.is_fresh(state) {
        return;
    }
    let key = Key {
        relations: state.relations_stamp,
        constructs: state.constructs.revision(),
        reading: state.reach.installed(),
        frame: trace.frame().clone(),
        options: trace.options,
    };
    let scene = gather(state);
    let (files, open) = (scene.files_read(), scene.file_count());
    let worked = work_out(state, &scene).map(Arc::new);
    drop(scene);
    let view = &mut state.trace_view;
    view.key = Some(key);
    view.files = files;
    view.open = open;
    view.worked = worked;
    view.count += 1;
}

/// The answers for the tray as it is now: the kept ones, or worked out here
/// when something changed since the frame began. `None` with the tray closed.
pub fn worked(state: &AppState) -> Option<Arc<Worked>> {
    state.trace.as_ref()?;
    if state.trace_view.is_fresh(state) {
        return state.trace_view.worked.clone();
    }
    work_out(state, &gather(state)).map(Arc::new)
}
