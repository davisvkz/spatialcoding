//! The wires of a frame: what they need to know of the canvas (obstacles,
//! the trace, the card under the pointer) and where their ends meet the code.

use super::level::{code_rows, semantic_area};
use super::SpatialCodingApp;
use crate::canvas::code_text::{code_font, name_x_range};
use crate::analysis::dependencies::LineSpan;
use crate::canvas::semantic::{CanvasMode, SemanticCache};
use crate::edges::edge_store::NameSpan;
use crate::edges::renderer as edge_renderer;
use crate::highlight::syntect_hl::Highlighter;
use crate::nodes::file_node::{line_height, FileNode};
use crate::nodes::lod::{LodLevel, RenderMode};
use crate::state::AppState;

impl SpatialCodingApp {
    /// What the wires need of this frame: the nodes on the screen they must
    /// not cross, the trace and the card under the pointer.
    fn wire_context(&self) -> edge_renderer::WireContext {
        let mode = self.state.canvas_mode();
        let store = &self.state.node_store;
        let viewport = &self.state.viewport;
        let canvas = self.state.canvas_rect;
        let obstacles = if mode == CanvasMode::Architecture {
            store
                .view
                .zoom_collapsed
                .iter()
                .filter_map(|id| store.get_folder(*id))
                .map(|folder| viewport.world_to_screen_rect(folder.bounds))
                .filter(|rect| rect.intersects(canvas))
                .collect()
        } else {
            let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
            store
                .file_nodes
                .values()
                .filter(|node| !store.view.hidden_files.contains(&node.id))
                .map(|node| viewport.world_to_screen_rect(node.world_rect(width, font)))
                .filter(|rect| rect.intersects(canvas))
                .collect()
        };
        // The open trace: its trail in gold, what it meets lit, the rest quiet.
        let traced = crate::trace::actions::on_canvas(&self.state);
        let ends = |pairs: Vec<(crate::trace::actions::CanvasMark, crate::trace::actions::CanvasMark)>| {
            let focus = |mark: crate::trace::actions::CanvasMark| edge_renderer::WireFocus { node: mark.node, lines: mark.lines };
            pairs.into_iter().map(|(from, to)| (focus(from), focus(to))).collect::<Vec<_>>()
        };
        edge_renderer::WireContext {
            obstacles,
            wire_count: self.state.edge_store.len(),
            focus: self.wire_focus(),
            pointer: self.state.hover_screen,
            trace: ends(traced.as_ref().map(|trace| trace.trail.clone()).unwrap_or_default()),
            lit: ends(traced.as_ref().map(|trace| trace.lit()).unwrap_or_default()),
            tracing: traced.is_some(),
        }
    }

    /// The card under the pointer, or the file when the level draws no cards
    /// (or the pointer is on none): the wires that touch it are lit.
    fn wire_focus(&self) -> Option<edge_renderer::WireFocus> {
        let pointer = self.state.hover_screen?;
        let world = self.state.viewport.screen_to_world(pointer);
        let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
        let node = self.state.node_store.node_at_position(world, width, font)?;
        let file = self.state.node_store.get_file(node)?;
        let lines = matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module)
            .then(|| self.semantic_blocks.card_at(node, pointer, &semantic_area(&self.state, file)))
            .flatten()
            .map(|(symbol, _)| (symbol.span.start, symbol.span.end));
        Some(edge_renderer::WireFocus { node, lines })
    }

    /// Paints the wires of one layer: the dependency edges that lie on it and,
    /// above the nodes, the wires of the pinned symbols, all by the one wire
    /// painter. Returns the wire under the pointer.
    pub(super) fn draw_edges(
        &mut self,
        painter: &egui::Painter,
        candidates: &[edge_renderer::Candidate],
        layer: edge_renderer::EdgeLayer,
    ) -> Option<edge_renderer::WireHover> {
        profiling::function_scope!();
        let wire_context = self.wire_context();
        let symbol_dim = self.symbol_dim();
        let (state, blocks, highlighter) = (&self.state, &self.semantic_blocks, &mut self.highlighter);
        let mut symbol_rect = |node: &FileNode, name: NameSpan| name_rect(state, blocks, highlighter, painter, node, name);
        let mut projected_anchor = |node: &FileNode, span: Option<LineSpan>| projected_anchor(state, blocks, node, span);
        let routing = edge_renderer::CollapseRouting {
            merge: state.settings.folders.merge_collapsed_edges || state.canvas_mode() == CanvasMode::Architecture,
            over_cards: matches!(state.canvas_mode(), CanvasMode::Module | CanvasMode::Code),
            symbol_dim,
            wires: wire_context,
        };
        let mut wires = edge_renderer::collect_wires(
            painter.clip_rect(),
            candidates,
            &state.edge_store,
            &state.node_store,
            &state.viewport,
            &state.edge_style,
            &state.selection,
            state.settings.font_size,
            &mut symbol_rect,
            &mut projected_anchor,
            &routing,
            layer,
        );
        // The pinned symbols' tokens were marked while the nodes were drawn.
        if layer == edge_renderer::EdgeLayer::Above {
            wires.extend(crate::ui::pin_overlay::token_wires(state.lsp.pins.pins(), &self.pin_marks));
        }
        edge_renderer::paint_wires(painter, wires, &routing.wires, &state.node_store, symbol_dim)
    }

    /// LSP "Dim Dependency Edges": how much the wires are dimmed while a
    /// symbol is active, and for 500 ms after the last one goes (v2
    /// "restores with a delay"); `None` when they are not.
    fn symbol_dim(&mut self) -> Option<f32> {
        let symbol_active =
            !self.state.selection.symbols().is_empty() || !self.state.lsp.pins.is_empty();
        let now = self.repaint.input(|i| i.time);
        if symbol_active {
            self.state.lsp.dim_until = now + crate::ui::lsp_panel::DIM_RESTORE_DELAY;
        }
        let holding = !symbol_active && now < self.state.lsp.dim_until;
        if holding {
            self.repaint.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let lsp = &self.state.settings.lsp;
        (lsp.dim_edges && (symbol_active || holding)).then_some(lsp.dim_pct)
    }
}

/// Where the name `name` of `node` is drawn on the screen, measured with the
/// same spans and font as the code is painted with: a wire's end is lit
/// there. `None` where no code is drawn, and for a node off screen: the wire
/// meets it at its port, out of sight anyway.
fn name_rect(
    state: &AppState,
    blocks: &SemanticCache,
    highlighter: &mut Highlighter,
    painter: &egui::Painter,
    node: &FileNode,
    name: NameSpan,
) -> Option<egui::Rect> {
    let zoom = state.viewport.zoom;
    let lod = LodLevel::from_zoom(zoom);
    let (font_size, look) = (state.settings.font_size, state.look());
    if state.canvas_mode().is_overview() || !lod.draws_code()
        || (state.canvas_mode() == CanvasMode::Module && blocks.has_blocks(node.id))
        || name.line >= node.code_lines()
    {
        return None;
    }
    let node_screen = state.viewport.world_to_screen_rect(node.world_rect(state.settings.node_width, font_size));
    if !painter.clip_rect().intersects(node_screen) {
        return None;
    }
    let spans = highlighter.highlight_file(&node.path, &node.content).get(name.line)?;
    let (x0, x1) = name_x_range(painter, lod, spans, name.start_byte, name.end_byte, font_size * zoom, look)?;
    let rows = code_rows(state, blocks, node);
    let row = rows.row(name.line)?;
    let origin = rows.text_origin(row);
    let line_h = line_height(font_size) * zoom;
    let line_top = origin.y;
    let (top, height) = if lod.render_mode() == RenderMode::Text {
        let text = node.content.lines().nth(name.line)?.get(name.start_byte..name.end_byte)?;
        let height = painter.layout_no_wrap(text.to_string(), code_font(look, font_size * zoom), egui::Color32::PLACEHOLDER).size().y;
        (line_top, height)
    } else {
        let height = (line_h - 2.0).max(1.0);
        (line_top + (line_h - height) * 0.5, height)
    };
    let rect = egui::Rect::from_min_max(
        egui::pos2(origin.x + x0, top),
        egui::pos2(origin.x + x1, top + height),
    );
    if rows.projected.is_none() {
        return node_screen.contains_rect(rect).then_some(rect);
    }
    let clipped = rect.intersect(row);
    clipped.is_positive().then_some(clipped)
}

/// Where a wire ends on `node` when the level draws the file as something
/// else than its source: the file's card at the overview levels, the card
/// holding `span` at Module, the row of `span` at Code when the file is drawn
/// as cards. `None` when the file is drawn as its source.
fn projected_anchor(state: &AppState, blocks: &SemanticCache, node: &FileNode, span: Option<LineSpan>) -> Option<egui::Rect> {
    let mode = state.canvas_mode();
    if mode.is_overview() {
        Some(semantic_area(state, node).file)
    } else if mode == CanvasMode::Module {
        blocks.tile_for_line(node.id, span?.start, &semantic_area(state, node))
    } else if mode == CanvasMode::Code {
        let rows = code_rows(state, blocks, node);
        if rows.projected.is_none() {
            return None;
        }
        rows.row(node.anchor_row(span?.start)?)
    } else {
        None
    }
}
