//! The layout of the files and the level they are drawn at: laying them out,
//! and keeping the construct the user looks at in place when the level
//! changes the shape the files are laid out at.

use super::SpatialCodingApp;
use crate::canvas::code_text::code_char_width;
use crate::canvas::semantic::{CanvasMode, CardArea, CodeRows, SemanticCache};
use crate::nodes::file_node::{line_height, FileNode, CODE_PADDING, HEADER_HEIGHT};
use crate::state::AppState;
use crate::workspace;

impl SpatialCodingApp {
    pub(super) fn apply_layout(&mut self) {
        self.sync_card_rows();
        let input = self.state.layout_input();
        crate::layout::hierarchical::apply_layout(
            &mut self.state.node_store,
            &self.state.edge_store,
            &input,
        );
        self.state.layout_dirty = false;
    }

    /// Reads how many rows the cards of each open file add to its source
    /// lines, and says whether a semantic level is on. The rows depend on the
    /// source only, so a layout keeps the same room for a file at every level
    /// and changing the level never moves a node. It runs before the frame's
    /// layout, so a file opened in the last frame is placed with its rows.
    /// Every open file is read, not only the ones in view, because a layout
    /// places them all; a wire then ends on the same card whether or not its
    /// file is in view.
    pub(super) fn sync_card_rows(&mut self) {
        let shape = self.layout_mode.shape();
        let char_width = code_char_width(self.state.settings.font_size);
        self.semantic_blocks.prepare_all(self.state.node_store.file_nodes.values(), char_width);
        for node in self.state.node_store.file_nodes.values_mut() {
            node.flow = self.semantic_blocks.flow_size(node.id);
            node.shape = shape;
        }
    }

    /// When the level now lays the files out at another shape than the one
    /// they are laid out at (their cards at Module and Code, their source at
    /// the others), lays them out again at the new one with its pins, and
    /// puts the construct the user was looking at back where it was on
    /// screen. Inside one shape a chosen level only zooms.
    pub(super) fn follow_level_shape(&mut self) {
        let mode = self.state.canvas_mode();
        let pending = self.state.pending_reframe.take();
        if mode.shape() == self.layout_mode.shape() {
            self.layout_mode = mode;
            if let Some(pending) = pending
                && let Some(zoom) = pending.zoom
            {
                // Around the pointer, else around the selected card.
                let selected = self.state.selection.symbols().first().map(|symbol| (symbol.node_id, symbol.span.start));
                let card = selected
                    .filter(|_| !pending.pointer)
                    .and_then(|(id, line)| self.anchor_point(id, Some(line)))
                    .map(|world| self.state.viewport.world_to_screen(world))
                    .filter(|at| self.state.canvas_rect.contains(*at));
                self.state.viewport.zoom_to(zoom, card.unwrap_or(pending.at));
            }
            return;
        }
        let center = if self.state.canvas_rect.is_positive() { self.state.canvas_rect.center() } else { egui::pos2(400.0, 300.0) };
        let reframe = pending.unwrap_or(crate::state::Reframe { at: center, zoom: None, from: self.layout_mode, pointer: false });
        // Read at the shape the files are drawn at now. Files that were just
        // opened (a restored session among them) have no place to keep yet:
        // the camera stays where it is.
        let fresh = self.state.layout_dirty || self.layout_when_indexed;
        let anchor = if fresh { None } else { self.level_anchor(reframe.at) };
        // Where it goes on the screen: where it is now, or the pointer when
        // the user drilled in at the pointer.
        let kept = anchor.and_then(|(id, line)| self.anchor_point(id, line)).map(|world| {
            let screen = self.state.viewport.world_to_screen(world);
            if self.state.canvas_rect.contains(screen) && !reframe.pointer { screen } else { reframe.at }
        });
        self.layout_mode = mode;
        workspace::apply_pins_of_shape(&mut self.state, mode.shape());
        self.apply_layout();
        let before = self.state.viewport.clone();
        let view = &mut self.state.viewport;
        let zoom = reframe.zoom.map_or(view.zoom, |zoom| zoom.clamp(crate::canvas::viewport::MIN_ZOOM, crate::canvas::viewport::MAX_ZOOM));
        (view.zoom, view.target_zoom, view.zoom_center, view.pan_target) = (zoom, zoom, None, None);
        match (anchor.and_then(|(id, line)| self.anchor_point(id, line)), kept) {
            (Some(world), Some(screen)) => self.state.viewport.offset = screen.to_vec2() / zoom - world.to_vec2(),
            _ => {
                self.state.viewport = before;
                if let Some(zoom) = reframe.zoom.filter(|_| !fresh) {
                    self.state.viewport.zoom_to(zoom, reframe.at);
                }
            }
        }
    }

    /// The file under `at` on the screen and the line of it there: the
    /// selected symbol's when it is in that file, else the card or the line
    /// under `at`. Read at the shape the files are laid out at.
    fn level_anchor(&self, at: egui::Pos2) -> Option<(u64, Option<usize>)> {
        let state = &self.state;
        let world = state.viewport.screen_to_world(at);
        let (width, font_size) = (state.settings.node_width, state.settings.font_size);
        let selected = state.selection.symbols().first().map(|symbol| (symbol.node_id, symbol.span.start));
        let under = state
            .node_store
            .file_nodes
            .values()
            .filter(|node| !state.node_store.view.hidden_files.contains(&node.id) && node.world_rect(width, font_size).contains(world))
            .min_by(|a, b| a.id.cmp(&b.id));
        // With nothing under the point, the file in view nearest to it.
        let visible = state.viewport.visible_world_rect(state.canvas_rect);
        let nearest = || {
            state
                .node_store
                .file_nodes
                .values()
                .filter(|node| !state.node_store.view.hidden_files.contains(&node.id))
                .map(|node| (node.world_rect(width, font_size), node.id))
                .filter(|(rect, _)| rect.intersects(visible))
                .min_by(|a, b| a.0.distance_sq_to_pos(world).total_cmp(&b.0.distance_sq_to_pos(world)).then(a.1.cmp(&b.1)))
                .map(|(_, id)| (id, None))
        };
        let Some(node) = under else {
            return selected.map(|(id, line)| (id, Some(line))).or_else(nearest);
        };
        if let Some((id, line)) = selected.filter(|(id, _)| *id == node.id) {
            return Some((id, Some(line)));
        }
        let line = if node.cards().is_some() {
            self.semantic_blocks.card_at(node.id, at, &semantic_area(state, node)).map(|(symbol, _)| symbol.span.start)
        } else {
            let first = node.position.y + HEADER_HEIGHT + CODE_PADDING;
            let row = ((world.y - first) / line_height(font_size)).floor();
            (row >= 0.0 && (row as usize) < node.code_lines()).then_some(row as usize)
        };
        Some((node.id, line))
    }

    /// Where on the world line `line` of file `id` starts as it is drawn
    /// now: the top left of its card when the file is drawn as its cards,
    /// the left of its row when it is drawn as its source, the top left of
    /// the file without a line.
    fn anchor_point(&self, id: u64, line: Option<usize>) -> Option<egui::Pos2> {
        let state = &self.state;
        let node = state.node_store.get_file(id)?;
        let (width, font_size) = (state.settings.node_width, state.settings.font_size);
        let rect = node.world_rect(width, font_size);
        let Some(line) = line else { return Some(rect.left_top()) };
        if node.cards().is_some() {
            let area = semantic_area(state, node);
            let card = self.semantic_blocks.card_starting_at(id, line, &area).or_else(|| self.semantic_blocks.tile_for_line(id, line, &area));
            return Some(card.map_or(rect.left_top(), |card| state.viewport.screen_to_world(card.left_top())));
        }
        let y = node.line_anchor_y(line, font_size).map_or(rect.top(), |y| y - line_height(font_size) * 0.5);
        Some(egui::pos2(rect.left(), y))
    }

    pub(super) fn project_focus(&mut self, fallback: egui::Pos2) -> egui::Pos2 {
        if self.state.canvas_mode() != CanvasMode::Code {
            return fallback;
        }
        let Some(target) = self.state.lsp.target else { return fallback };
        let Some(node) = self.state.node_store.get_file(target.node_id) else { return fallback };
        let settings = &self.state.settings;
        self.semantic_blocks.prepare(node, code_char_width(settings.font_size));
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        if rows.projected.is_none() {
            return fallback;
        }
        rows.row(target.start_line.min(node.visible_lines().saturating_sub(1)))
            .map_or(fallback, |row| self.state.viewport.screen_to_world(row.center()))
    }
}

pub(super) fn semantic_area(state: &AppState, node: &FileNode) -> CardArea {
    let zoom = state.viewport.zoom;
    let file = state.viewport.world_to_screen_rect(node.world_rect(state.settings.node_width, state.settings.font_size));
    CardArea {
        file, first_line_y: file.top() + (HEADER_HEIGHT + CODE_PADDING) * zoom,
        line_h: line_height(state.settings.font_size) * zoom,
        body_rows: node.marker_offset(), zoom, mode: state.canvas_mode(),
    }
}

pub(super) fn code_rows<'a>(state: &AppState, cache: &'a SemanticCache, node: &FileNode) -> CodeRows<'a> {
    CodeRows {
        area: semantic_area(state, node),
        projected: cache.code_rows(node.id, state.canvas_mode()),
        visible_lines: node.visible_lines(),
        tail_row: node.marker_offset(),
    }
}
