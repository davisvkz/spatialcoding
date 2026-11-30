//! What the app does with the trace tray: opens it on a construct, moves
//! through it and describes it. The commands, the hover bar and the tray's own
//! buttons all come here, so each of them does the same thing.

use serde_json::{Value, json};

use super::{CallSite, Direction, Scene, TraceState, TrayMode, call_sites, connected, counts, rows, totals, visible_members, widen_target};
use crate::model::{ConstructKey, Job};
use crate::state::AppState;
use crate::workspace;

type Outcome = Result<Value, String>;

/// The tray's view of the open files.
pub fn scene_of(state: &AppState) -> Scene<'_> {
    Scene::new(&state.relations, state.node_store.file_nodes.keys().filter_map(|&id| state.constructs.read(id).map(|constructs| (id, constructs))))
}

/// Runs `f` with the tray and what it can see. `None` with the tray closed.
pub fn with_trace<R>(state: &mut AppState, f: impl FnOnce(&mut TraceState, &Scene) -> R) -> Option<R> {
    let mut trace = state.trace.take()?;
    let out = f(&mut trace, &scene_of(state));
    state.trace = Some(trace);
    Some(out)
}

/// The key of the file a node shows.
pub fn file_key(state: &AppState, node: u64) -> Option<ConstructKey> {
    let file = state.node_store.get_file(node)?;
    let relative = state.loaded_dir.as_deref().and_then(|root| file.path.strip_prefix(root).ok()).unwrap_or(&file.path);
    Some(ConstructKey::file(relative))
}

/// The file node a key is in, when it is open.
pub fn node_of(state: &AppState, key: &ConstructKey) -> Option<u64> {
    let part = key.file_part();
    state.node_store.file_nodes.keys().copied().find(|&id| file_key(state, id).is_some_and(|file| file.as_str() == part))
}

/// Reads the constructs of a file now, for the ones no edge mentions.
fn ensure_constructs(state: &mut AppState, node: u64) {
    let Some(file) = state.node_store.get_file(node) else { return };
    let job = Job { id: node, hash: file.content_hash, path: &file.path, text: &file.content };
    let root = state.loaded_dir.clone();
    state.constructs.fill(&[job], root.as_deref());
}

/// The construct whose declaration is on `line` of node `node`, or else the
/// innermost one that holds the line.
pub fn construct_at(state: &mut AppState, node: u64, line: usize) -> Option<ConstructKey> {
    ensure_constructs(state, node);
    let file = state.constructs.read(node)?;
    Some(file.declared_at_line(line).unwrap_or_else(|| file.innermost_at_line(line)).key.clone())
}

/// What the user has selected: the symbol, or else the file.
pub fn selected_key(state: &mut AppState) -> Option<ConstructKey> {
    if let Some(symbol) = state.selection.symbols().first().cloned() {
        return construct_at(state, symbol.node_id, symbol.name_span.line);
    }
    let node = state.selection.primary?;
    file_key(state, node)
}

/// Opens the tray on `key`, or starts a new trail in the open one.
pub fn open(state: &mut AppState, key: ConstructKey, direction: Direction) {
    if let Some(node) = node_of(state, &key) {
        ensure_constructs(state, node);
    }
    match &mut state.trace {
        Some(trace) => {
            trace.explore(key, direction);
            if trace.tray == TrayMode::Minimized {
                trace.tray = TrayMode::Docked;
            }
        }
        None => state.trace = Some(TraceState::new(key, direction)),
    }
}

fn require_open(state: &AppState) -> Result<(), String> {
    if state.trace.is_some() { Ok(()) } else { Err("the trace tray is not open".into()) }
}

/// The places of the perspective the tray is reading.
pub fn sites(trace: &TraceState, scene: &Scene) -> Vec<CallSite> {
    trace.perspective().map(|(other, direction)| call_sites(scene, trace.primary(), &other, direction)).unwrap_or_default()
}

/// A construct of the trace as the canvas finds it: the file node it is in
/// and its lines there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasMark {
    pub node: u64,
    /// First and last line; `None` for a whole file.
    pub lines: Option<(usize, usize)>,
    /// The line its card starts on.
    pub decl_line: usize,
}

/// What the canvas shows of the open tray: the construct being traced, its
/// callers or dependencies, the one in focus and the current call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasTrace {
    pub primary: Option<CanvasMark>,
    pub connected: Vec<CanvasMark>,
    pub focus: Option<CanvasMark>,
    pub direction: Direction,
    /// File node and 0-based line of the current call site.
    pub site: Option<(u64, usize)>,
}

impl CanvasTrace {
    /// The ends of the wires on the traced path, as (user, used): a caller
    /// uses the traced construct, which uses its dependencies.
    pub fn wires(&self) -> Vec<(CanvasMark, CanvasMark)> {
        let Some(primary) = self.primary else { return Vec::new() };
        self.connected
            .iter()
            .map(|other| match self.direction {
                Direction::Callers => (*other, primary),
                Direction::Dependencies => (primary, *other),
            })
            .collect()
    }

    /// The lines of file `node` that are part of the trace: a card that
    /// holds none of them is not.
    pub fn lines_of(&self, node: u64) -> std::collections::HashSet<usize> {
        self.primary
            .iter()
            .chain(&self.connected)
            .chain(&self.focus)
            .filter(|mark| mark.node == node)
            .map(|mark| mark.decl_line)
            .collect()
    }
}

/// What the canvas shows of the tray, or `None` with the tray closed. Only
/// constructs of open files have a mark.
pub fn on_canvas(state: &AppState) -> Option<CanvasTrace> {
    let trace = state.trace.as_ref()?;
    let scene = scene_of(state);
    let mark = |key: &ConstructKey| {
        let construct = scene.construct(key)?;
        let node = scene.node_of(key)?;
        let whole = matches!(construct.kind, crate::model::ConstructKind::File | crate::model::ConstructKind::Directory);
        Some(CanvasMark {
            node,
            lines: (!whole).then_some((construct.lines.start, construct.lines.end)),
            decl_line: construct.decl_line,
        })
    };
    let frame = trace.frame();
    let places = sites(trace, &scene);
    Some(CanvasTrace {
        primary: mark(trace.primary()),
        connected: rows_of(trace, &scene).iter().filter_map(mark).collect(),
        focus: frame.focus.as_ref().and_then(mark),
        direction: trace.direction(),
        site: places.get(frame.call_site.min(places.len().saturating_sub(1))).map(|site| (site.node, site.line)),
    })
}

fn rows_of(trace: &TraceState, scene: &Scene) -> Vec<ConstructKey> {
    rows(&connected(scene, trace.primary(), trace.direction()))
}

/// The tray as the commands answer it.
pub fn describe(state: &AppState) -> Value {
    let Some(trace) = &state.trace else { return json!({ "open": false }) };
    let scene = scene_of(state);
    let frame = trace.frame();
    let primary = trace.primary();
    let (callers, dependencies) = counts(&scene, primary);
    let view = visible_members(&scene, frame, &trace.options);
    let places = sites(trace, &scene);
    let shown = connected(&scene, primary, frame.direction);
    json!({
        "open": true,
        "primary": primary.as_str(),
        "trail": frame.trail.iter().map(|step| step.key.as_str()).collect::<Vec<_>>(),
        "direction": frame.direction.label(),
        "callers": callers,
        "dependencies": dependencies,
        "rows": rows(&shown).iter().map(|key| key.as_str().to_owned()).collect::<Vec<_>>(),
        "calls": totals(&shown).0,
        "focus": frame.focus.as_ref().map(|key| key.as_str()),
        "members": { "shown": view.shown.len(), "total": view.total },
        "call_site": { "index": if places.is_empty() { 0 } else { frame.call_site + 1 }, "count": places.len() },
        "position": { "at": trace.position().0, "of": trace.position().1 },
        "files": scene.file_count(),
        "loading": state.deps.is_waiting(),
    })
}

/// Opens (or restarts) the tray on `args.key`, or on what is selected.
pub fn explore(state: &mut AppState, args: &Value) -> Outcome {
    let direction = match args.get("direction").and_then(Value::as_str) {
        Some("dependencies") => Direction::Dependencies,
        _ => Direction::Callers,
    };
    let key = match args.get("key").and_then(Value::as_str) {
        Some(text) => ConstructKey::new(text),
        None => selected_key(state).ok_or("select a file or a symbol first, or pass a key")?,
    };
    open(state, key, direction);
    Ok(describe(state))
}

/// h and l: opens the column; with it open, follows the picked row, or picks
/// the first.
pub fn side(state: &mut AppState, direction: Direction) -> Outcome {
    require_open(state)?;
    with_trace(state, |trace, scene| {
        if trace.direction() != direction {
            trace.set_direction(direction);
        } else if trace.frame().focus.is_some() {
            trace.step_into();
        } else {
            let rows = rows_of(trace, scene);
            trace.move_row(&rows, 1);
        }
    });
    Ok(describe(state))
}

/// j and k.
pub fn move_row(state: &mut AppState, delta: i32) -> Outcome {
    require_open(state)?;
    with_trace(state, |trace, scene| {
        let rows = rows_of(trace, scene);
        trace.move_row(&rows, delta);
    });
    Ok(describe(state))
}

pub fn step_into(state: &mut AppState) -> Outcome {
    require_open(state)?;
    if !with_trace(state, |trace, _| trace.step_into()).unwrap_or(false) {
        return Err("pick a caller or a dependency first".into());
    }
    Ok(describe(state))
}

/// Shift+H and Shift+L: the step before or after on the trail.
pub fn step_trail(state: &mut AppState, forward: bool) -> Outcome {
    require_open(state)?;
    let moved = with_trace(state, |trace, _| if forward { trace.step_forward() } else { trace.step_back() }).unwrap_or(false);
    if !moved {
        return Err(if forward { "this is the last step of the trail" } else { "this is the first step of the trail" }.into());
    }
    Ok(describe(state))
}

/// The history: where the tray was before.
pub fn history(state: &mut AppState, forward: bool) -> Outcome {
    require_open(state)?;
    let moved = with_trace(state, |trace, _| if forward { trace.go_forward() } else { trace.go_back() }).unwrap_or(false);
    if !moved {
        return Err(if forward { "nothing ahead in the history" } else { "nothing before in the history" }.into());
    }
    Ok(describe(state))
}

/// The construct that holds the one being read, read instead.
pub fn widen(state: &mut AppState, to: Option<ConstructKey>) -> Outcome {
    require_open(state)?;
    let result = with_trace(state, |trace, scene| {
        let target = match to {
            Some(key) => Ok(key),
            None => widen_target(scene, trace.primary()),
        }?;
        trace.widen(target);
        Ok::<(), &'static str>(())
    });
    if let Some(Err(why)) = result {
        return Err(why.into());
    }
    Ok(describe(state))
}

/// `.` and `,`: the next or previous place of the perspective, shown on the
/// canvas.
pub fn call_site(state: &mut AppState, delta: i64) -> Outcome {
    require_open(state)?;
    let place = with_trace(state, |trace, scene| {
        let places = sites(trace, scene);
        if places.is_empty() {
            return None;
        }
        let at = trace.step_call_site(delta, places.len());
        places.get(at).map(|place| (place.node, place.line))
    })
    .flatten();
    let (node, line) = place.ok_or("there are no call sites to go to")?;
    workspace::pan_to_line(state, node, line);
    Ok(describe(state))
}

/// "go to X on the canvas".
pub fn go_to(state: &mut AppState, key: Option<ConstructKey>) -> Outcome {
    require_open(state)?;
    let key = match key {
        Some(key) => key,
        None => state.trace.as_ref().map(|trace| trace.primary().clone()).ok_or("the trace tray is not open")?,
    };
    let node = node_of(state, &key).ok_or("that construct is not open on the canvas")?;
    let line = scene_of(state).construct(&key).map_or(0, |construct| construct.decl_line);
    state.selection.select(node);
    workspace::pan_to_line(state, node, line);
    Ok(describe(state))
}

/// Esc: lets go of the relative focus, or else closes the tray. False when
/// the tray is not open.
pub fn escape(state: &mut AppState) -> bool {
    let Some(trace) = &mut state.trace else { return false };
    if !trace.release_focus() {
        state.trace = None;
    }
    true
}

pub fn clear_focus(state: &mut AppState) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.release_focus();
    }
    Ok(describe(state))
}

pub fn close(state: &mut AppState) -> Outcome {
    require_open(state)?;
    state.trace = None;
    Ok(describe(state))
}

/// Maximizes the tray, or brings it back.
pub fn toggle_maximize(state: &mut AppState) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.tray = if trace.tray == TrayMode::Maximized { TrayMode::Docked } else { TrayMode::Maximized };
    }
    Ok(describe(state))
}

/// Folds the tray down to its header, or opens it again.
pub fn toggle_minimize(state: &mut AppState) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.tray = if trace.tray == TrayMode::Minimized { TrayMode::Docked } else { TrayMode::Minimized };
    }
    Ok(describe(state))
}

/// Whether the tray's columns can be trusted to be complete: false while the
/// dependency indexer still waits for answers.
pub fn is_loading(state: &AppState) -> bool {
    state.deps.is_waiting()
}
