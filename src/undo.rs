//! Undo and redo of the canvas (`canvas:undo`, `canvas:redo`): which files
//! are open, where they sit and which folders are collapsed. The history is
//! kept by watching the canvas: when its snapshot changes and no drag is in
//! progress, the previous snapshot becomes an undo step (a drag is one step).

use std::path::PathBuf;

use crate::state::AppState;

/// Most steps kept.
const MAX_STEPS: usize = 100;

/// One open file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileSnap {
    path: PathBuf,
    /// Position in half world px, so float noise is no change.
    x: i32,
    y: i32,
    collapsed: bool,
    /// The user put it there (see `FileNode::pinned`).
    pinned: bool,
}

/// What undo restores.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    files: Vec<FileSnap>,
    folders: Vec<(PathBuf, bool)>,
}

impl Snapshot {
    /// A number that is the same while [`capture`](Self::capture) would give
    /// the same snapshot: read every frame, where the snapshot itself (a
    /// copy of every path, sorted) is only taken when this changes. Each
    /// node adds a hash of what the snapshot keeps of it, so the order the
    /// nodes are met in does not matter. A file is told apart by the hash of
    /// its path and text, kept on the node.
    pub fn mark(state: &AppState) -> u64 {
        use std::hash::{Hash, Hasher};
        let of = |parts: (u8, u64, i32, i32, bool, bool)| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            parts.hash(&mut hasher);
            hasher.finish()
        };
        let store = &state.node_store;
        let files = store.file_nodes.values().fold(0u64, |acc, n| {
            acc.wrapping_add(of((0, n.content_hash ^ n.id.rotate_left(32), (n.position.x * 2.0).round() as i32, (n.position.y * 2.0).round() as i32, n.collapsed, n.pinned)))
        });
        let folders = store.folder_nodes.values().fold(0u64, |acc, f| acc.wrapping_add(of((1, f.id, 0, 0, f.collapsed, false))));
        files.wrapping_add(folders).wrapping_add(store.generation().wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    pub fn capture(state: &AppState) -> Self {
        let mut files: Vec<FileSnap> = state
            .node_store
            .file_nodes
            .values()
            .map(|n| FileSnap {
                path: n.path.clone(),
                x: (n.position.x * 2.0).round() as i32,
                y: (n.position.y * 2.0).round() as i32,
                collapsed: n.collapsed,
                pinned: n.pinned,
            })
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let mut folders: Vec<(PathBuf, bool)> =
            state.node_store.folder_nodes.values().map(|f| (f.path.clone(), f.collapsed)).collect();
        folders.sort();
        Self { files, folders }
    }

    /// Puts the canvas back: closes files that were not open, opens the ones
    /// that were, restores positions and folder collapse.
    pub fn apply(&self, state: &mut AppState) {
        let wanted: std::collections::HashSet<&PathBuf> = self.files.iter().map(|f| &f.path).collect();
        let extra: Vec<u64> =
            state.node_store.file_nodes.values().filter(|n| !wanted.contains(&n.path)).map(|n| n.id).collect();
        crate::workspace::remove_nodes(state, &extra);
        let open: std::collections::HashSet<PathBuf> =
            state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
        let missing: Vec<PathBuf> = self.files.iter().filter(|f| !open.contains(&f.path)).map(|f| f.path.clone()).collect();
        crate::workspace::open_files(state, &missing);
        for snap in &self.files {
            if let Some(node) = state.node_store.file_nodes.values_mut().find(|n| n.path == snap.path) {
                node.position = egui::pos2(snap.x as f32 / 2.0, snap.y as f32 / 2.0);
                node.collapsed = snap.collapsed;
                node.pinned = snap.pinned;
                // The pins follow: a restored pinned file is pinned where it
                // is now, and one that was not pinned loses its pin.
                if snap.pinned {
                    state.pins.pin(&node.path, node.position);
                } else {
                    state.pins.unpin(&node.path);
                }
            }
        }
        for (path, collapsed) in &self.folders {
            let id = state.node_store.folder_nodes.values().find(|f| &f.path == path).map(|f| f.id);
            if let Some(id) = id {
                crate::folder_actions::set_many(state, &[id], *collapsed);
            }
        }
        // The restored positions are the ones to keep: no auto layout.
        state.layout_dirty = false;
    }
}

/// Seconds a changed canvas must rest before the change is a step: a layout
/// that settles over several frames after opening files is one step.
pub const SETTLE_SECONDS: f64 = 0.3;

#[derive(Debug, Default)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The snapshot at the last quiet moment.
    committed: Option<Snapshot>,
    /// A changed snapshot and since when it has not changed again.
    pending: Option<(Snapshot, f64)>,
    /// The [`Snapshot::mark`] of the canvas the last time it was watched.
    seen: Option<u64>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// True while a change waits to settle (the app keeps repainting).
    pub fn is_settling(&self) -> bool {
        self.pending.is_some()
    }

    /// Watches the canvas without copying it while it is the same: `mark` is
    /// its [`Snapshot::mark`], and `capture` is only called when the mark is
    /// not the one of the last frame. Call once a frame, as
    /// [`observe`](Self::observe).
    pub fn watch(&mut self, mark: u64, capture: impl FnOnce() -> Snapshot, dragging: bool, now: f64) {
        if self.seen != Some(mark) {
            self.seen = Some(mark);
            self.observe(capture(), dragging, now);
            return;
        }
        // The canvas is as it was a frame ago: either at rest, or a change
        // waiting to settle, whose snapshot is the one already taken.
        if let Some((pending, _)) = self.pending.take_if(|(_, since)| !dragging && now - *since >= SETTLE_SECONDS) {
            self.commit(pending);
        }
    }

    /// `current` has settled: what was there before is a step back.
    fn commit(&mut self, current: Snapshot) {
        if let Some(committed) = self.committed.take() {
            self.undo.push(committed);
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.committed = Some(current);
        self.pending = None;
    }

    /// Watches the canvas. Call once a frame with the app time `now`;
    /// `dragging` while a pointer button is down so a drag is one step.
    pub fn observe(&mut self, current: Snapshot, dragging: bool, now: f64) {
        let Some(committed) = &self.committed else {
            self.committed = Some(current);
            return;
        };
        if *committed == current {
            self.pending = None;
            return;
        }
        match &mut self.pending {
            Some((pending, since)) if *pending == current => {
                if !dragging && now - *since >= SETTLE_SECONDS {
                    self.commit(current);
                }
            }
            _ => self.pending = Some((current, now)),
        }
    }
}

/// Watches the canvas of this frame for [`History`]: a change that has
/// rested [`SETTLE_SECONDS`] becomes a step, and while `dragging` it waits.
/// The canvas is only copied when its [`Snapshot::mark`] changed. Call once
/// a frame with the app time `now`.
pub fn watch_canvas(state: &mut AppState, dragging: bool, now: f64) {
    let mark = Snapshot::mark(state);
    let mut history = std::mem::take(&mut state.history);
    history.watch(mark, || Snapshot::capture(state), dragging, now);
    state.history = history;
}

/// `canvas:undo`: the canvas as it was before the last change.
pub fn undo(state: &mut AppState) -> bool {
    let mut history = std::mem::take(&mut state.history);
    let Some(previous) = history.undo.pop() else {
        state.history = history;
        return false;
    };
    if let Some(now) = history.committed.take() {
        history.redo.push(now);
    }
    previous.apply(state);
    history.pending = None;
    history.seen = None;
    history.committed = Some(Snapshot::capture(state));
    state.history = history;
    true
}

/// `canvas:redo`: what the last undo took back.
pub fn redo(state: &mut AppState) -> bool {
    let mut history = std::mem::take(&mut state.history);
    let Some(next) = history.redo.pop() else {
        state.history = history;
        return false;
    };
    if let Some(now) = history.committed.take() {
        history.undo.push(now);
    }
    next.apply(state);
    history.pending = None;
    history.seen = None;
    history.committed = Some(Snapshot::capture(state));
    state.history = history;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(files: &[(&str, i32)]) -> Snapshot {
        Snapshot {
            files: files.iter().map(|(p, x)| FileSnap { path: (*p).into(), x: *x, y: 0, collapsed: false, pinned: false }).collect(),
            folders: Vec::new(),
        }
    }

    /// Watching by the mark gives the steps that watching every snapshot
    /// gives, and takes a snapshot only on the frames where the mark changed.
    #[test]
    fn a_canvas_watched_by_its_mark_is_copied_only_when_the_mark_changes() {
        // (x of the file, dragging, time): a start, a drag of three frames,
        // its release, the rest that makes it a step, and still frames.
        let frames: Vec<(i32, bool, f64)> = vec![
            (0, false, 0.0),
            (0, false, 0.1),
            (10, true, 1.0),
            (20, true, 1.016),
            (30, true, 1.032),
            (30, false, 1.1),
            (30, false, 1.2),
            (30, false, 1.5),
            (30, false, 1.6),
            (30, false, 9.0),
            (40, false, 9.1),
            (40, false, 9.2),
            (40, false, 9.5),
            (30, false, 9.6),
            (30, false, 9.61),
            (40, false, 9.62),
            (40, false, 10.0),
        ];
        let (mut by_mark, mut by_snapshot) = (History::default(), History::default());
        let mut copies = 0;
        for &(x, dragging, now) in &frames {
            by_mark.watch(
                x as u64,
                || {
                    copies += 1;
                    snap(&[("a", x)])
                },
                dragging,
                now,
            );
            by_snapshot.observe(snap(&[("a", x)]), dragging, now);
            assert_eq!((&by_mark.undo, &by_mark.committed, &by_mark.pending), (&by_snapshot.undo, &by_snapshot.committed, &by_snapshot.pending), "at {now}");
        }
        assert_eq!(by_mark.undo.len(), 2, "the drag and the move to 40; going to 30 and back at once is no step");
        assert_eq!(copies, 7, "one for each frame the canvas was another than the frame before");
    }

    #[test]
    fn a_change_becomes_a_step_once_it_settles_and_a_drag_is_one_step() {
        let mut h = History::default();
        h.observe(snap(&[("a", 0)]), false, 0.0);
        assert!(!h.can_undo(), "the first snapshot is a start, not a step");
        // A drag: the position changes every frame while the button is down.
        for (i, x) in [10, 20, 30].into_iter().enumerate() {
            h.observe(snap(&[("a", x)]), true, 1.0 + i as f64 * 0.016);
        }
        h.observe(snap(&[("a", 30)]), false, 1.1);
        assert!(!h.can_undo() && h.is_settling(), "not yet: it has not rested");
        h.observe(snap(&[("a", 30)]), false, 1.1 + SETTLE_SECONDS + 0.01);
        assert_eq!(h.undo, vec![snap(&[("a", 0)])], "the whole drag is one step");
        assert!(!h.is_settling());
        h.observe(snap(&[("a", 30)]), false, 5.0);
        assert_eq!(h.undo.len(), 1, "no change, no step");
    }

    #[test]
    fn changes_that_keep_coming_are_one_step() {
        let mut h = History::default();
        h.observe(snap(&[]), false, 0.0);
        // Files open, then an auto layout moves them a few frames later.
        h.observe(snap(&[("a", 0)]), false, 1.0);
        h.observe(snap(&[("a", 50)]), false, 1.1);
        h.observe(snap(&[("a", 50)]), false, 1.1 + SETTLE_SECONDS + 0.01);
        assert_eq!(h.undo, vec![snap(&[])], "one step back to the empty canvas");
    }

    /// The frame call of the app: a file opened on the canvas becomes an
    /// undo step once it has rested and the pointer is up, and undo takes
    /// it back.
    #[test]
    fn watching_the_canvas_each_frame_makes_a_settled_change_a_step() {
        let mut state = AppState::default();
        watch_canvas(&mut state, false, 0.0);
        state.node_store.add_file("a.rs".into(), "fn a() {}\n".into(), egui::Pos2::ZERO);
        watch_canvas(&mut state, false, 1.0);
        assert!(state.history.is_settling() && !state.history.can_undo(), "not before it rests");
        watch_canvas(&mut state, true, 1.0 + SETTLE_SECONDS + 0.01);
        assert!(!state.history.can_undo(), "not while the pointer is down");
        watch_canvas(&mut state, false, 2.0);
        assert!(state.history.can_undo(), "the opened file is a step");
        assert!(undo(&mut state));
        assert!(state.node_store.file_nodes.is_empty());
    }

    #[test]
    fn a_new_change_clears_redo_and_the_stack_is_bounded() {
        let mut h = History::default();
        h.observe(snap(&[]), false, 0.0);
        let mut t = 0.0;
        for i in 0..(MAX_STEPS as i32 + 20) {
            t += 1.0;
            h.observe(snap(&[("a", i + 1)]), false, t);
            h.observe(snap(&[("a", i + 1)]), false, t + SETTLE_SECONDS + 0.01);
        }
        assert_eq!(h.undo.len(), MAX_STEPS);
        h.redo.push(snap(&[("x", 1)]));
        t += 1.0;
        h.observe(snap(&[("b", 1)]), false, t);
        h.observe(snap(&[("b", 1)]), false, t + SETTLE_SECONDS + 0.01);
        assert!(!h.can_redo());
    }
}
