//! What is under the pointer on the canvas: the symbol or token a click
//! picks, the identifier a rest queries, and the card the hover bar is over.

use super::level::{code_rows, semantic_area};
use super::SpatialCodingApp;
use crate::canvas::code_text::{code_char_width, name_x_range};
use crate::canvas::semantic::CanvasMode;
use crate::nodes::file_node::{line_height, FileNode, CODE_PADDING, HEADER_HEIGHT};
use crate::nodes::lod::LodLevel;
use crate::nodes::selection::SelectedSymbol;
use crate::state::AppState;
use crate::ui;

impl SpatialCodingApp {
    pub(super) fn module_cards(&self, id: u64) -> bool {
        self.state.canvas_mode() == CanvasMode::Module && self.semantic_blocks.has_blocks(id)
    }

    pub(super) fn pick_canvas_symbol(&mut self, painter: &egui::Painter, id: u64, screen: egui::Pos2) -> Option<SelectedSymbol> {
        if self.state.canvas_mode().is_overview() {
            return None;
        }
        if !self.module_cards(id) && let Some(symbol) = self.symbol_at(painter, id, screen) {
            return Some(symbol);
        }
        if !matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code) {
            return None;
        }
        let node = self.state.node_store.get_file(id)?;
        self.semantic_blocks.symbol_at(id, screen, &semantic_area(&self.state, node))
    }

    /// Whether `world` is on the "Long file" row of the collapsed long file
    /// `node_id`.
    pub(super) fn marker_hit(&self, node_id: u64, world: egui::Pos2) -> bool {
        if self.state.canvas_mode().is_overview() {
            return false;
        }
        let Some(node) = self.state.node_store.get_file(node_id) else { return false };
        if node.marker_row().is_none() {
            return false;
        }
        let line_h = line_height(self.state.settings.font_size);
        let top = node.position.y + HEADER_HEIGHT + CODE_PADDING + node.marker_offset() * line_h;
        (top..top + line_h).contains(&world.y)
    }

    /// Symbol Mapping for a click at `world` inside file node `node_id`: the
    /// `(line, byte column)` of the token the region maps to, if the click is
    /// in the code area.
    pub(super) fn mapped_token(&self, node_id: u64, world: egui::Pos2) -> Option<(usize, usize)> {
        if self.state.canvas_mode().is_overview() || self.module_cards(node_id) {
            return None;
        }
        let node = self.state.node_store.get_file(node_id)?;
        let screen = self.state.viewport.world_to_screen(world);
        let (line, text, columns) = self.code_column_at(node, screen)?;
        let byte = text.char_indices().nth(columns).map_or(text.len(), |(i, _)| i);
        let token = crate::analysis::symbol_mapping::map_click(&node.path, &node.content, line, byte)?;
        Some((token.line, token.start))
    }

    /// Pick only the exact name returned by LSP, measured with the same token
    /// spans and font as painting. Whitespace and keywords select the file.
    fn symbol_at(&mut self, painter: &egui::Painter, node_id: u64, screen: egui::Pos2) -> Option<SelectedSymbol> {
        let node = self.state.node_store.get_file(node_id)?;
        let zoom = self.state.viewport.zoom;
        let lod = LodLevel::from_zoom(zoom);
        if !lod.draws_code() {
            return None;
        }
        let font_size = self.state.settings.font_size;
        let look = self.state.look();
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        let line = rows.line_at(screen)?;
        let code_x = rows.text_origin(rows.row(line)?).x;
        let spans = self.highlighter.highlight_file(&node.path, &node.content).get(line)?;
        for occurrence in self.state.deps.symbol_occurrences(&node.path, line) {
            let (_, start, end) = occurrence.name_span;
            let Some((x0, x1)) = name_x_range(painter, lod, spans, start, end, font_size * zoom, look) else { continue };
            if screen.x < code_x + x0 || screen.x >= code_x + x1 { continue }
            let definition = self.state.node_store.file_nodes.values()
                .find(|n| n.path == occurrence.definition_path)?;
            let (line, start_byte, end_byte) = occurrence.definition_name_span;
            return Some(SelectedSymbol {
                node_id: definition.id,
                name_span: crate::edges::edge_store::NameSpan { line, start_byte, end_byte },
                span: crate::analysis::dependencies::LineSpan::of_range(occurrence.symbol.range),
                label: occurrence.symbol.kind.label().to_string(),
            });
        }
        None
    }

    /// Query On Hover over the canvas: the identifier under the pointer, once
    /// it has rested, is pinned as a preview (see `symbol_pins::update_hover`).
    pub(super) fn update_canvas_symbol_hover(&mut self, ui: &egui::Ui, response: &egui::Response) {
        if !self.state.settings.lsp.query_on_hover || !response.hovered() {
            return;
        }
        let quiet = !ui.input(|i| i.pointer.any_down()) && !self.state.space_held;
        let token = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|_| quiet)
            .and_then(|screen| self.hover_token(screen));
        let now = ui.input(|i| i.time);
        if let Some(wait) = ui::symbol_pins::update_hover(Some(ui.ctx()), &mut self.state, token, now) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
    }

    /// The context bar over the block the pointer rests on (Module and Code
    /// levels): follows the pointer, draws the bar once it is due and carries
    /// out the button pressed.
    pub(super) fn update_hover_bar(&mut self, ui: &egui::Ui) {
        use crate::ui::hover_bar::{self, BarAction};

        let ctx = ui.ctx();
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let viewport = &self.state.viewport;
        let steady = (viewport.zoom - viewport.target_zoom).abs() < 0.001 && viewport.pan_target.is_none();
        let quiet = !ctx.input(|i| i.pointer.any_down())
            && !self.state.space_held
            && steady
            && !self.state.show_command_palette;
        // On the canvas itself: not over a dialog or another panel. The bar's
        // own layer counts as the canvas, so the block under it keeps the bar.
        let over_canvas = pointer.is_some_and(|at| {
            self.state.canvas_rect.contains(at)
                && ctx.layer_id_at(at).is_none_or(|layer| {
                    layer == hover_bar::layer() || layer.order == egui::Order::Background
                })
        });
        let candidate = if matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code) && quiet && over_canvas {
            pointer.and_then(|screen| self.card_under(screen))
        } else {
            None
        };
        hover_bar::track(&mut self.state.hover_bar, candidate, pointer, now);
        if let Some(left) = hover_bar::wait_left(&self.state.hover_bar, now)
            && left > 0.0
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        let Some((action, target)) = hover_bar::show(ctx, &mut self.state, now) else { return };
        let id = target.symbol.node_id;
        let name = target.symbol.name_span;
        self.state.selection.select_symbol(id, target.symbol.clone(), false);
        ui::symbol_pins::pin(Some(ctx), &mut self.state, id, name.line, name.start_byte, false);
        match action {
            BarAction::Explore | BarAction::Callers => open_trace_on_symbol(&mut self.state, id, name.line, crate::trace::Direction::Callers),
            BarAction::Dependencies => open_trace_on_symbol(&mut self.state, id, name.line, crate::trace::Direction::Dependencies),
        }
        self.state.hover_bar = Default::default();
        ctx.request_repaint();
    }

    /// The named block of a file node under `screen`, with its card.
    fn card_under(&self, screen: egui::Pos2) -> Option<crate::state::HoverTarget> {
        let world = self.state.viewport.screen_to_world(screen);
        let id = self.state.node_store.node_at_position(world, self.state.settings.node_width, self.state.settings.font_size)?;
        let node = self.state.node_store.get_file(id)?;
        let (symbol, card) = self.semantic_blocks.card_at(id, screen, &semantic_area(&self.state, node))?;
        Some(crate::state::HoverTarget { symbol, card })
    }

    /// The identifier under `screen` in a file node's code: node, position
    /// and name. Only where code is drawn.
    fn hover_token(&self, screen: egui::Pos2) -> Option<(u64, crate::analysis::lsp::Position, String)> {
        let zoom = self.state.viewport.zoom;
        if self.state.canvas_mode().is_overview() || !LodLevel::from_zoom(zoom).draws_code() {
            return None;
        }
        let world = self.state.viewport.screen_to_world(screen);
        let id = self.state.node_store.node_at_position(world, self.state.settings.node_width, self.state.settings.font_size)?;
        if self.module_cards(id) {
            return None;
        }
        let node = self.state.node_store.get_file(id)?;
        let (line, text, columns) = self.code_column_at(node, screen)?;
        let (byte, c) = text.char_indices().nth(columns)?;
        if !(c.is_alphanumeric() || c == '_' || c == '$') {
            return None;
        }
        let name = ui::symbol_pins::word_at(text, byte);
        let start = text[..byte].rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$')).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
        let position = crate::analysis::lsp::Position { line, character: crate::analysis::symbol_mapping::utf16_column(text, start) };
        Some((id, position, name))
    }

    /// The line of `node` drawn at `screen`, its text, and the column of
    /// the code font `screen` is at in it.
    fn code_column_at<'a>(&self, node: &'a FileNode, screen: egui::Pos2) -> Option<(usize, &'a str, usize)> {
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        let line = rows.line_at(screen)?;
        let origin = rows.text_origin(rows.row(line)?);
        let text = node.content.lines().nth(line)?;
        let columns = ((screen.x - origin.x) / code_char_width(self.state.settings.font_size * self.state.viewport.zoom)).max(0.0) as usize;
        Some((line, text, columns))
    }
}

/// Opens the trace tray on the construct declared on `line` of node `node`:
/// the block the hover bar is on, selected or not.
fn open_trace_on_symbol(state: &mut AppState, node: u64, line: usize, direction: crate::trace::Direction) {
    if let Some(key) = crate::trace::actions::construct_at(state, node, line) {
        crate::trace::actions::open(state, key, direction);
    }
}
