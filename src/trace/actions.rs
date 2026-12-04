//! What the app does with the trace tray: opens it on a construct, moves
//! through it and describes it. The commands, the hover bar and the tray's own
//! buttons all come here, so each of them does the same thing.

use serde_json::{Value, json};

use super::{CallSite, Direction, Scene, TraceState, TrayMode, call_sites, connected, counts, rows, totals, visible_members, widen_target};
use crate::model::{ConstructKey, Job};
use crate::state::AppState;
use crate::workspace;

type Outcome = Result<Value, String>;

/// The tray's view of the open files and of the closed ones read so far.
pub fn scene_of(state: &AppState) -> Scene<'_> {
    super::view::scene(state)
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CanvasMark {
    pub node: u64,
    /// First and last line; `None` for a whole file.
    pub lines: Option<(usize, usize)>,
    /// The line its card starts on.
    pub decl_line: usize,
}

/// What the canvas shows of the open tray. The trail is gold; what the
/// traced construct meets is lit in the wires' own colors; everything else
/// is quiet. With a caller or dependency picked (the relative focus) only it
/// and the members it touches stay lit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasTrace {
    pub primary: Option<CanvasMark>,
    /// The other steps of the trail.
    pub steps: Vec<CanvasMark>,
    /// The links of the trail, as (user, used), in the order of the steps.
    pub trail: Vec<(CanvasMark, CanvasMark)>,
    /// What uses the traced construct and what it uses: both sides, whatever
    /// column the tray has open.
    pub callers: Vec<CanvasMark>,
    pub dependencies: Vec<CanvasMark>,
    pub focus: Option<CanvasMark>,
    /// The members of the traced construct that are part of the trace: all
    /// of them, or with a focus the ones it touches.
    pub members: Vec<CanvasMark>,
    pub direction: Direction,
    /// File node and 0-based line of the current call site.
    pub site: Option<(u64, usize)>,
    /// The bytes of the name at that call site, counted from the start of
    /// its line: what the callout boxes. `None` when only the line is known.
    pub site_name: Option<(usize, usize)>,
    /// Whether the call site is read through a picked caller or dependency
    /// (the relative focus) or from the step before on the trail.
    pub relative: bool,
}

impl CanvasTrace {
    /// The ends of the wires that are lit, as (user, used): a caller uses
    /// the traced construct, which uses its dependencies. With a focus, the
    /// one pair it makes with the traced construct. Each pair is there once.
    pub fn lit(&self) -> Vec<(CanvasMark, CanvasMark)> {
        let Some(primary) = self.primary else { return Vec::new() };
        let mut pairs: Vec<(CanvasMark, CanvasMark)> = match self.focus {
            Some(focus) => vec![match self.direction {
                Direction::Callers => (focus, primary),
                Direction::Dependencies => (primary, focus),
            }],
            None => self.callers.iter().map(|caller| (*caller, primary)).chain(self.dependencies.iter().map(|used| (primary, *used))).collect(),
        };
        let mut seen = std::collections::HashSet::new();
        pairs.retain(|pair| seen.insert(*pair));
        pairs
    }

    /// The constructs next to the traced one that are lit: the picked one,
    /// or with none picked every caller and dependency.
    pub fn neighbours(&self) -> Vec<CanvasMark> {
        match self.focus {
            Some(focus) => vec![focus],
            None => self.callers.iter().chain(&self.dependencies).copied().collect(),
        }
    }

    /// The lines of file `node` that are part of the trace: a card that
    /// holds none of them is veiled.
    pub fn lines_of(&self, node: u64) -> std::collections::HashSet<usize> {
        self.primary
            .iter()
            .filter(|primary| primary.lines.is_some())
            .chain(&self.steps)
            .chain(&self.neighbours())
            .chain(&self.members)
            .filter(|mark| mark.node == node)
            .map(|mark| mark.decl_line)
            .collect()
    }

    /// The files that hold something of the trace: at the levels that draw
    /// no cards, the others are veiled.
    pub fn nodes(&self) -> std::collections::HashSet<u64> {
        self.primary.iter().chain(&self.steps).chain(&self.neighbours()).map(|mark| mark.node).collect()
    }
}

/// What the canvas shows of the tray, or `None` with the tray closed. Only
/// constructs of open files have a mark.
pub fn on_canvas(state: &AppState) -> Option<CanvasTrace> {
    super::view::worked(state).map(|worked| worked.canvas.clone())
}

fn rows_of(trace: &TraceState, scene: &Scene) -> Vec<ConstructKey> {
    rows(&connected(scene, trace.primary(), trace.direction()))
}

/// The marks of the tray on the canvas, from the places and the callers and
/// dependencies already worked out. Read from the tray as it is now, so the
/// canvas never shows the marks of the step before.
pub(super) fn canvas_of(trace: &TraceState, scene: &Scene, places: &[CallSite], callers: &[ConstructKey], dependencies: &[ConstructKey]) -> CanvasTrace {
    let mark = |key: &ConstructKey| {
        let construct = scene.construct(key)?;
        let node = scene.open_node_of(key)?;
        let whole = matches!(construct.kind, crate::model::ConstructKind::File | crate::model::ConstructKind::Directory);
        Some(CanvasMark {
            node,
            lines: (!whole).then_some((construct.lines.start, construct.lines.end)),
            decl_line: construct.decl_line,
        })
    };
    let frame = trace.frame();
    let primary = trace.primary();
    let place = places.get(frame.call_site.min(places.len().saturating_sub(1))).filter(|site| !super::reach::is_closed_id(site.node));
    let site_name = place.and_then(|site| {
        let line = scene.file(&site.from)?.line_bytes(site.line);
        (site.bytes != line && site.bytes.start >= line.start).then(|| (site.bytes.start - line.start, site.bytes.end - line.start))
    });
    // A step is a dependency of the one before it (which uses it) or a
    // caller of it.
    let trail = frame
        .trail
        .windows(2)
        .filter_map(|pair| {
            let (before, after) = (mark(&pair[0].key)?, mark(&pair[1].key)?);
            Some(match pair[1].via? {
                Direction::Dependencies => (before, after),
                Direction::Callers => (after, before),
            })
        })
        .collect();
    let mut members: Vec<CanvasMark> = match &frame.focus {
        Some(focus) => super::touched(scene, primary, frame.direction, Some(focus)).iter().filter_map(mark).collect(),
        None => super::members(scene, primary).iter().filter_map(mark).collect(),
    };
    // The touched ones come out of a set: the same marks are always equal.
    members.sort_by_key(|mark| (mark.node, mark.decl_line));
    CanvasTrace {
        primary: mark(primary),
        steps: frame.trail.iter().enumerate().filter(|(index, _)| *index != frame.primary).filter_map(|(_, step)| mark(&step.key)).collect(),
        trail,
        callers: callers.iter().filter_map(mark).collect(),
        dependencies: dependencies.iter().filter_map(mark).collect(),
        focus: frame.focus.as_ref().and_then(mark),
        members,
        direction: trace.direction(),
        site: place.map(|site| (site.node, site.line)),
        site_name,
        relative: frame.focus.is_some(),
    }
}

/// The tray as the commands answer it.
pub fn describe(state: &AppState) -> Value {
    profiling::function_scope!();
    let Some(trace) = &state.trace else { return json!({ "open": false }) };
    let scene = scene_of(state);
    let frame = trace.frame();
    let primary = trace.primary();
    let (callers, dependencies) = counts(&scene, primary);
    let view = visible_members(&scene, frame, &trace.options);
    let places = sites(trace, &scene);
    let shown = connected(&scene, primary, frame.direction);
    let closed: Vec<String> = rows(&shown).iter().filter(|key| scene.is_closed(key)).map(|key| key.as_str().to_owned()).collect();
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
        "filter": frame.focus.is_some() && !frame.unfiltered,
        "members": { "shown": view.shown.len(), "total": view.total },
        "call_site": { "index": if places.is_empty() { 0 } else { frame.call_site + 1 }, "count": places.len() },
        "position": { "at": trace.position().0, "of": trace.position().1 },
        "keys": if trace.keys { "tray" } else { "canvas" },
        "height": trace.resize_to.unwrap_or(trace.height),
        "column_width": trace.column_width,
        "files": scene.file_count(),
        "closed_files": scene.closed_count(),
        "closed_rows": closed,
        "left_out": scene.left_out(),
        "loading": is_loading(state),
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

/// Opens the tray on a trail already walked, each step used by the one
/// before it: `args.keys`, as a story trace of the structural diff gives them.
pub fn explore_trail(state: &mut AppState, args: &Value) -> Outcome {
    let keys: Vec<ConstructKey> =
        args.get("keys").and_then(Value::as_array).map(|keys| keys.iter().filter_map(Value::as_str).map(ConstructKey::new).collect()).unwrap_or_default();
    open_trail(state, keys)?;
    Ok(describe(state))
}

/// Opens the tray on the trail `steps`, read at its last step.
pub fn open_trail(state: &mut AppState, steps: Vec<ConstructKey>) -> Result<(), String> {
    if steps.is_empty() {
        return Err("a trail needs at least one step".into());
    }
    for key in &steps {
        if let Some(node) = node_of(state, key) {
            ensure_constructs(state, node);
        }
    }
    match &mut state.trace {
        Some(trace) => {
            trace.explore_trail(steps);
            if trace.tray == TrayMode::Minimized {
                trace.tray = TrayMode::Docked;
            }
        }
        None => state.trace = TraceState::with_trail(steps),
    }
    Ok(())
}

/// Space and Shift+Space: who the plain keys belong to, the canvas or the
/// tray.
pub fn give_keys(state: &mut AppState, to_tray: bool) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.keys = to_tray;
    }
    Ok(describe(state))
}

/// How far an arrow on the bar moves the top of the tray.
pub const RESIZE_STEP: f32 = 40.0;

/// Makes the docked tray `delta` taller (or shorter, when negative).
pub fn resize(state: &mut AppState, delta: f32) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.tray = TrayMode::Docked;
        trace.resize_to = Some((trace.resize_to.unwrap_or(trace.height) + delta).max(0.0));
    }
    Ok(describe(state))
}

/// Makes the docked tray as tall as `height`.
pub fn resize_to(state: &mut AppState, height: f32) -> Outcome {
    require_open(state)?;
    if let Some(trace) = &mut state.trace {
        trace.tray = TrayMode::Docked;
        trace.resize_to = Some(height.max(0.0));
    }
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
    // A place in a closed file is read in the tray: the canvas stays as it is.
    if !super::reach::is_closed_id(node) {
        workspace::pan_to_line(state, node, line);
    }
    Ok(describe(state))
}

/// "go to X on the canvas".
pub fn go_to(state: &mut AppState, key: Option<ConstructKey>) -> Outcome {
    require_open(state)?;
    let key = match key {
        Some(key) => key,
        None => state.trace.as_ref().map(|trace| trace.primary().clone()).ok_or("the trace tray is not open")?,
    };
    let scene = scene_of(state);
    let line = scene.construct(&key).map_or(0, |construct| construct.decl_line);
    let closed = scene.node_of(&key).and_then(|id| scene.closed_file(id)).map(|file| file.path.clone());
    let node = match (node_of(state, &key), closed) {
        (Some(node), _) => node,
        // Asking for a construct of a closed file opens the file.
        (None, Some(path)) => workspace::open_file(state, &path),
        (None, None) => return Err("that construct is not in a file that was read".into()),
    };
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

/// The Filter of the relative notice: narrows the members to the ones the
/// picked row touches, or shows them all with the row still picked.
pub fn filter(state: &mut AppState, on: bool) -> Outcome {
    require_open(state)?;
    if !state.trace.as_mut().is_some_and(|trace| trace.set_filter(on)) {
        return Err("pick a caller or a dependency first".into());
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

/// "Open on the canvas": the file of the picked caller or dependency, or
/// else of the construct being traced, opened and shown.
pub fn open_on_canvas(state: &mut AppState) -> Outcome {
    require_open(state)?;
    let key = state.trace.as_ref().map(|trace| trace.frame().focus.clone().unwrap_or_else(|| trace.primary().clone()));
    go_to(state, key)
}

/// Whether the tray's columns can be trusted to be complete: false while the
/// dependency indexer still waits for answers or the closed files are being
/// read.
pub fn is_loading(state: &AppState) -> bool {
    state.deps.is_waiting() || state.reach.is_loading()
}
