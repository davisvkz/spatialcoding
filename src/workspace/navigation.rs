//! The detail level, and moving the view to a point, a file or a line.

use std::path::Path;

use crate::canvas::semantic::CanvasMode;
use crate::state::AppState;
use crate::ui::lsp_panel::LineHighlight;

use super::long_files::expand_file;
use super::open::{find_file_node, open_file};

/// Chooses the semantic detail level and shows it at the level's preset zoom.
/// What the user is looking at stays where it is on screen: the point under
/// `pointer` when given, else the selected symbol or file when it is in view,
/// else the center of the canvas.
///
/// The canvas does it next frame, where the cards are known: the selected
/// card stays where it is rather than the middle of its file. A level that
/// lays the files out at another shape (Module and Code draw them as their
/// cards) lays them out again, and puts the construct under that point back
/// where it was on screen.
pub fn set_detail_level(state: &mut AppState, level: CanvasMode, pointer: Option<egui::Pos2>) {
    let from = state.settings.canvas_mode;
    state.settings.canvas_mode = level;
    let rect = if state.canvas_rect.is_positive() {
        state.canvas_rect
    } else {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
    };
    let at = pointer
        .or_else(|| selection_screen_anchor(state).filter(|at| rect.contains(*at)))
        .unwrap_or_else(|| rect.center());
    // The first level chosen since the last frame says what the files are
    // drawn as now, to read what is under the point.
    let from = state.pending_reframe.map_or(from, |pending| pending.from);
    state.pending_reframe = Some(crate::state::Reframe { at, zoom: level.preset_zoom(), from, pointer: pointer.is_some() });
}

/// Where the selected symbol (its first line) or file is on screen now.
fn selection_screen_anchor(state: &AppState) -> Option<egui::Pos2> {
    let font_size = state.settings.font_size;
    let (id, line) = match state.selection.symbols().first() {
        Some(symbol) => (symbol.node_id, Some(symbol.span.start)),
        None => (state.selection.primary?, None),
    };
    let node = state.node_store.get_file(id)?;
    let rect = node.world_rect(state.settings.node_width, font_size);
    let y = line
        .and_then(|line| node.line_anchor_y(line, font_size))
        .unwrap_or(rect.center().y);
    Some(state.viewport.world_to_screen(egui::pos2(rect.center().x, y)))
}

/// Brings the point of the world under `screen_point` to the middle of the
/// canvas, without changing the zoom; it glides there with Smooth Transition.
pub fn center_on_screen_point(state: &mut AppState, screen_point: egui::Pos2) {
    let world = state.viewport.screen_to_world(screen_point);
    center_on_world_point(state, world);
}

/// Brings `world` to the middle of the canvas (of the part of it the
/// floating trace tray does not cover), without changing the zoom.
pub fn center_on_world_point(state: &mut AppState, world: egui::Pos2) {
    let rect = if state.canvas_rect.is_positive() {
        // The middle of what the trace tray leaves in view.
        state.above_tray(state.canvas_rect, state.canvas_rect.left(), state.canvas_rect.right())
    } else {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
    };
    let vp = &mut state.viewport;
    vp.zoom_center = None;
    let target = rect.center().to_vec2() / vp.zoom - world.to_vec2();
    if state.settings.lsp.smooth_transition {
        vp.pan_target = Some(target);
    } else {
        vp.pan_target = None;
        vp.offset = target;
    }
}

/// One level up or down from the current one.
pub fn step_detail_level(state: &mut AppState, more: bool) {
    let current = state.canvas_mode();
    let next = if more { current.more_detail() } else { current.less_detail() };
    if let Some(next) = next {
        set_detail_level(state, next, None);
    }
}

/// Shows line `line` (0-based) of `path`: opens the file if it is not on the
/// canvas, makes it the only selection, marks the line as the LSP target and
/// asks the canvas to center on it next frame. Returns the node id.
pub fn focus_location(state: &mut AppState, path: &Path, line: usize) -> u64 {
    let id = find_file_node(state, path).unwrap_or_else(|| open_file(state, path));
    focus_open_file(state, id, Some(line));
    id
}

/// Follows an indexed edge without opening new files or inventing line evidence.
pub fn focus_dependency_endpoint(state: &mut AppState, id: u64, line: Option<usize>) {
    let Some(node) = state.node_store.get_file(id) else {
        return;
    };
    let line = line.filter(|&line| line < node.line_count);
    if line.is_some_and(|line| line >= node.code_lines()) {
        expand_file(state, id);
    }
    let mut folders = Vec::new();
    let mut parent = state.node_store.file_folder(id);
    while let Some(folder) = parent {
        if state.node_store.get_folder(folder).is_some_and(|node| node.collapsed) {
            folders.push(folder);
        }
        parent = state.node_store.folder_parent(folder);
    }
    if !folders.is_empty() {
        crate::folder_actions::set_many(state, &folders, false);
    }
    focus_open_file(state, id, line);
}

/// Brings line `line` (0-based) of file node `id` to the middle of the canvas
/// and marks it, the way a reference jump does, but without changing the zoom,
/// the detail level or the selection: it is for looking around, not for
/// reading. A line past the ones the node shows opens the node's code; a
/// collapsed folder around it opens.
pub fn pan_to_line(state: &mut AppState, id: u64, line: usize) {
    let Some(node) = state.node_store.get_file(id) else { return };
    let line = line.min(node.line_count.saturating_sub(1));
    if line >= node.code_lines() {
        expand_file(state, id);
    }
    let mut folders = Vec::new();
    let mut parent = state.node_store.file_folder(id);
    while let Some(folder) = parent {
        if state.node_store.get_folder(folder).is_some_and(|node| node.collapsed) {
            folders.push(folder);
        }
        parent = state.node_store.folder_parent(folder);
    }
    if !folders.is_empty() {
        crate::folder_actions::set_many(state, &folders, false);
    }
    state.lsp.target = Some(LineHighlight { node_id: id, start_line: line, end_line: line });
    let Some(node) = state.node_store.get_file(id) else { return };
    let font_size = state.settings.font_size;
    let rect = node.world_rect(state.settings.node_width, font_size);
    let shown = line.min(node.visible_lines().saturating_sub(1));
    let y = node.line_anchor_y(shown, font_size).unwrap_or(rect.center().y);
    center_on_world_point(state, egui::pos2(rect.center().x, y));
}

fn focus_open_file(state: &mut AppState, id: u64, line: Option<usize>) {
    state.selection.select(id);
    state.lsp.target = line.map(|line| LineHighlight {
        node_id: id,
        start_line: line,
        end_line: line,
    });
    if let Some(node) = state.node_store.get_file(id) {
        let font_size = state.settings.font_size;
        let rect = node.world_rect(state.settings.node_width, font_size);
        let y = line.map_or(rect.top() + crate::nodes::file_node::HEADER_HEIGHT / 2.0, |line| {
            // Lines past the visible ones aim at the last row.
            let shown = line.min(node.visible_lines().saturating_sub(1));
            node.line_anchor_y(shown, font_size).unwrap_or(rect.center().y)
        });
        state.pending_focus = Some(egui::pos2(rect.center().x, y));
    }
}
