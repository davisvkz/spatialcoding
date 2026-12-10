//! The layout, the pins the user gives files, and the remembered session.

use std::collections::HashSet;
use std::path::PathBuf;

use crate::canvas::semantic::CanvasMode;
use crate::state::AppState;

use super::open::open_files;

/// Lays the canvas out with the Layout panel settings, keeping the primary
/// selection where it is on screen: the view, and a pending jump to a
/// location, move with it.
pub fn apply_layout_keeping_selection(state: &mut AppState) {
    let anchor = state.selection.primary;
    let before = anchor.and_then(|id| state.node_store.get_file(id)).map(|n| n.position);
    let input = state.layout_input();
    crate::layout::hierarchical::apply_layout(
        &mut state.node_store,
        &state.edge_store,
        &input,
    );
    state.layout_dirty = false;
    let after = anchor.and_then(|id| state.node_store.get_file(id)).map(|n| n.position);
    if let (Some(before), Some(after)) = (before, after) {
        let delta = after - before;
        state.viewport.offset -= delta;
        if let Some(focus) = state.pending_focus.as_mut() {
            *focus += delta;
        }
    }
}

/// Pins what the user moved: a file where it is, or every file of a folder
/// (a folder moves its files). The position goes into the project's pins.
pub fn pin_moved(state: &mut AppState, id: u64) {
    let ids: Vec<u64> = if state.node_store.get_file(id).is_some() {
        vec![id]
    } else if let Some(folder) = state.node_store.get_folder(id) {
        let path = folder.path.clone();
        state.node_store.file_nodes.values().filter(|file| file.path.starts_with(&path)).map(|file| file.id).collect()
    } else {
        return;
    };
    for id in ids {
        if let Some(file) = state.node_store.get_file_mut(id) {
            file.pinned = true;
            state.pins.pin(&file.path, file.position);
        }
    }
}

/// Lets the layout place the selected files again: a selected file loses its
/// pin, and so does every file of a selected folder. Returns how many were
/// unpinned.
pub fn unpin_selected(state: &mut AppState) -> usize {
    let folders: Vec<PathBuf> =
        state.selection.selected_ids().filter_map(|id| state.node_store.get_folder(id)).map(|folder| folder.path.clone()).collect();
    let selected: HashSet<u64> = state.selection.selected_ids().collect();
    let mut unpinned = 0;
    for file in state.node_store.file_nodes.values_mut() {
        let chosen = selected.contains(&file.id) || folders.iter().any(|folder| file.path.starts_with(folder));
        if chosen && file.pinned {
            file.pinned = false;
            state.pins.unpin(&file.path);
            unpinned += 1;
        }
    }
    if unpinned > 0 {
        apply_layout_keeping_selection(state);
    }
    unpinned
}

/// What is on the canvas now, to bring back when the project is opened
/// again; `None` without a project.
pub fn capture_session(state: &AppState) -> Option<crate::layout::pins::Session> {
    let root = state.loaded_dir.as_deref()?;
    let mut open: Vec<String> =
        state.node_store.file_nodes.values().filter_map(|file| crate::layout::pins::relative_to(root, &file.path)).collect();
    open.sort();
    let view = &state.viewport;
    // Where the camera is going, not a frame of the way there.
    let offset = view.pan_target.unwrap_or(view.offset);
    Some(crate::layout::pins::Session { open, offset: [offset.x, offset.y], zoom: view.target_zoom, level: state.canvas_mode().name().to_owned() })
}

/// Opens the files of the remembered session and puts the camera and the
/// detail level back. Returns how many files it opened.
pub fn restore_session(state: &mut AppState) -> usize {
    let Some(session) = state.pins.session().cloned() else { return 0 };
    let paths: Vec<PathBuf> = session.open.iter().filter_map(|relative| state.pins.absolute(relative)).collect();
    let opened = open_files(state, &paths).len();
    if let Some(level) = crate::canvas::semantic::CanvasMode::from_name(&session.level)
        .or_else(|| session.level.eq_ignore_ascii_case("classic").then_some(CanvasMode::Code)) {
        state.settings.canvas_mode = level;
    }
    if session.zoom.is_finite() && session.zoom > 0.0 && session.offset.iter().all(|v| v.is_finite()) {
        let view = &mut state.viewport;
        (view.zoom, view.target_zoom) = (session.zoom, session.zoom);
        view.offset = egui::vec2(session.offset[0], session.offset[1]);
        (view.pan_target, view.zoom_center) = (None, None);
        // The camera is where it was left: do not fit the view to the files.
        state.pending_fit = false;
    }
    opened
}

/// Forgets every position the user gave and lays the files out again.
pub fn reset_manual_positions(state: &mut AppState) {
    state.pins.clear();
    for file in state.node_store.file_nodes.values_mut() {
        file.pinned = false;
    }
    apply_layout_keeping_selection(state);
}

/// Puts back the pins of the shape the files are laid out at now: a file
/// pinned at that shape goes where it was pinned, the others are free.
pub fn apply_pins_of_shape(state: &mut AppState, shape: crate::nodes::file_node::Shape) {
    state.pins.set_shape(shape);
    for file in state.node_store.file_nodes.values_mut() {
        match state.pins.get(&file.path) {
            Some(position) => (file.position, file.pinned) = (position, true),
            None => file.pinned = false,
        }
    }
}
