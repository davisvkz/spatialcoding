//! The file nodes on the canvas: their cards or code at each level and zoom,
//! with the marks under the code (ports, edge ends, the trace, the CST, the
//! pointer and the pinned symbols).

mod code;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::level::{code_rows, semantic_area};
use super::SpatialCodingApp;
use crate::canvas::code_text::{
    clamp_or_mid, code_char_width, draw_fitted_label, paint_cst_tint, paint_long_file_marker, FILE_NAME_MIN_PX,
};
use crate::canvas::ghosts::package_ghosts;
use crate::canvas::look::CanvasLook;
use crate::canvas::scope_palette::scope_palette;
use crate::canvas::semantic::{CanvasMode, CardMarks, SemanticCache, MIN_LABEL_PX};
use crate::edges::edge_store::SpanHighlight;
use crate::edges::ports::Port;
use crate::git::structural::ChangeState;
use crate::highlight::syntect_hl::Highlighter;
use crate::model::Hue;
use crate::nodes::file_node::{line_height, FileNode, CODE_PADDING, CODE_PAD_X, HEADER_HEIGHT};
use crate::nodes::lod::LodLevel;
use crate::state::AppState;
use crate::trace::actions::CanvasTrace;
use crate::ui;
use crate::ui::theme::Theme;

impl SpatialCodingApp {
    /// Paints every file node in view; one off screen only anchors the
    /// pinned tokens the wires from the visible ones reach.
    pub(super) fn draw_file_nodes(
        &mut self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
        ports: &HashMap<u64, Vec<Port>>,
    ) {
        profiling::function_scope!();
        let mut pin_marks: Vec<ui::pin_overlay::PinMark> = Vec::new();
        // The tints are brought up to date first: painting only reads them.
        for id in FileFrame::tinted_files(&self.state, &self.semantic_blocks, canvas_rect) {
            self.state.cst.refresh_tint(&self.state.node_store, id, &self.state.settings.cst);
        }
        let frame = FileFrame::new(&self.state, &self.semantic_blocks, &self.changed_cards, canvas_rect);
        for node in self.state.node_store.file_nodes.values() {
            frame.paint_node(painter, node, ports, &mut self.highlighter, &mut pin_marks);
        }
        self.pin_marks = pin_marks;
    }
}

/// What every file node of a frame is painted with, read once per frame.
struct FileFrame<'a> {
    state: &'a AppState,
    blocks: &'a SemanticCache,
    /// The cards that changed in the comparison of the Changes panel.
    changed_cards: &'a HashMap<u64, HashMap<usize, ChangeState>>,
    canvas_rect: egui::Rect,
    visible_world: egui::Rect,
    zoom: f32,
    lod: LodLevel,
    mode: CanvasMode,
    look: &'static CanvasLook,
    node_width: f32,
    font_size: f32,
    /// The files with a result of the open Search panel: filled at L5.
    search_hits: HashSet<PathBuf>,
    edge_spans: HashMap<u64, Vec<SpanHighlight>>,
    related: Option<HashMap<u64, HashSet<usize>>>,
    /// At the levels that draw no cards, the files of the open trace: a file
    /// with nothing of it is veiled whole.
    traced_files: Option<HashSet<u64>>,
    /// At Module and Code, the open trace: it says which cards are read and
    /// comes before the selection.
    trace: Option<CanvasTrace>,
}

impl<'a> FileFrame<'a> {
    fn new(
        state: &'a AppState,
        blocks: &'a SemanticCache,
        changed_cards: &'a HashMap<u64, HashMap<usize, ChangeState>>,
        canvas_rect: egui::Rect,
    ) -> Self {
        let zoom = state.viewport.zoom;
        let lod = LodLevel::from_zoom(zoom);
        let mode = state.canvas_mode();
        let search_hits = if lod.semantic_fill() { state.search_hit_files() } else { Default::default() };
        let on_canvas = crate::trace::actions::on_canvas(state);
        let traced_files = on_canvas.as_ref().filter(|_| mode.is_overview()).map(|trace| trace.nodes());
        let trace = on_canvas.filter(|_| matches!(mode, CanvasMode::Code | CanvasMode::Module));
        Self {
            state,
            blocks,
            changed_cards,
            canvas_rect,
            visible_world: state.viewport.visible_world_rect(canvas_rect),
            zoom,
            lod,
            mode,
            look: state.look(),
            node_width: state.settings.node_width,
            font_size: state.settings.font_size,
            search_hits,
            edge_spans: state.edge_store.focused_spans(&state.selection, &state.edge_style),
            related: related_lines(state),
            traced_files,
            trace,
        }
    }

    /// The files painted with their CST tint this frame, in the order they
    /// are painted: the ones in view [`Self::shows_tint`] holds for.
    fn tinted_files(state: &AppState, blocks: &SemanticCache, canvas_rect: egui::Rect) -> Vec<u64> {
        let (mode, lod) = (state.canvas_mode(), LodLevel::from_zoom(state.viewport.zoom));
        if mode.is_overview() {
            return Vec::new();
        }
        let visible_world = state.viewport.visible_world_rect(canvas_rect);
        let (width, font_size) = (state.settings.node_width, state.settings.font_size);
        let hidden = &state.node_store.view.hidden_files;
        state
            .node_store
            .file_nodes
            .values()
            .filter(|node| !hidden.contains(&node.id) && node.world_rect(width, font_size).intersects(visible_world))
            .filter(|node| shows_tint(state, lod, node, file_cards(mode, blocks, node.id)))
            .map(|node| node.id)
            .collect()
    }

    fn theme(&self) -> &'a Theme {
        &self.state.theme
    }

    /// One file node, as the level and the zoom draw it.
    fn paint_node(
        &self,
        painter: &egui::Painter,
        node: &FileNode,
        ports: &HashMap<u64, Vec<Port>>,
        highlighter: &mut Highlighter,
        pin_marks: &mut Vec<ui::pin_overlay::PinMark>,
    ) {
        if self.state.node_store.view.hidden_files.contains(&node.id) {
            return;
        }
        let world_rect = node.world_rect(self.node_width, self.font_size);
        if !world_rect.intersects(self.visible_world) {
            self.anchor_offscreen_pins(node, pin_marks);
            return;
        }
        let screen_rect = self.state.viewport.world_to_screen_rect(world_rect);
        let selected = self.state.selection.is_selected(node.id);
        let border_color = if selected { self.look.selected_border } else { self.look.node_border };
        if self.mode.is_overview() {
            self.paint_overview_card(painter, node, screen_rect, border_color);
            return;
        }
        let module_cards = self.mode == CanvasMode::Module && self.blocks.has_blocks(node.id);
        let cards = file_cards(self.mode, self.blocks, node.id);
        self.paint_file_labels(painter, node, screen_rect, cards);
        if !self.lod.draws_code() && !cards {
            self.paint_far_block(painter, node, screen_rect, selected, border_color);
            return;
        }
        let header_rect = self.paint_file_frame(painter, node, screen_rect, selected, border_color, cards);
        if node.content.is_empty() {
            return;
        }
        let zoom = self.zoom;
        let code_origin = egui::pos2(
            screen_rect.left() + CODE_PAD_X * zoom,
            header_rect.bottom() + CODE_PADDING * zoom,
        );
        let line_h = line_height(self.font_size) * zoom;
        let code_clip = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
        if cards {
            self.paint_cards(&code_clip, node, screen_rect);
        }
        if module_cards {
            if node.marker_row().is_some() {
                paint_long_file_marker(&code_clip, node, screen_rect, code_origin.y + node.marker_offset() * line_h, line_h, self.font_size * zoom, self.theme());
            }
            return;
        }
        let lines = if self.lod.draws_code() {
            let highlighted = highlighter.highlight_file(&node.path, &node.content);
            &highlighted[..highlighted.len().min(node.code_lines())]
        } else {
            &[]
        };
        let code = code::Code { clip: &code_clip, node, screen_rect, origin: code_origin, line_h, lines, cards };
        self.paint_code_area(&code, ports, pin_marks);
    }

    /// Off screen: no painting, but its pinned tokens still anchor the edges
    /// that reach them from the visible ones.
    fn anchor_offscreen_pins(&self, node: &FileNode, pin_marks: &mut Vec<ui::pin_overlay::PinMark>) {
        if self.mode == CanvasMode::Code
            && !self.state.lsp.pins.is_empty() && self.lod.draws_code() && !node.content.is_empty()
        {
            ui::pin_overlay::paint_node(
                None, self.state.lsp.pins.pins(), node.id, &node.path, &node.content,
                &code_rows(self.state, self.blocks, node), code_char_width(self.font_size * self.zoom), pin_marks,
            );
        }
    }

    /// Architecture and Package: the file's card, veiled when the open trace
    /// holds nothing of it.
    fn paint_overview_card(&self, painter: &egui::Painter, node: &FileNode, screen_rect: egui::Rect, border_color: egui::Color32) {
        self.draw_semantic_file_card(painter, node, screen_rect, border_color, self.zoom);
        if self.traced_files.as_ref().is_some_and(|files| !files.contains(&node.id)) {
            crate::canvas::card_style::paint_veil(painter, screen_rect);
        }
    }

    /// The name floating above a file drawn as code, and the sticky pill at
    /// the canvas top once the node's top has scrolled off.
    fn paint_file_labels(&self, painter: &egui::Painter, node: &FileNode, screen_rect: egui::Rect, cards: bool) {
        let theme = self.theme();
        let canvas_rect = self.canvas_rect;
        // v2 Code Canvas style: no interior header bar; the file name
        // floats above the rectangle as a secondary label.
        let label_anchor = screen_rect.center_top() - egui::vec2(0.0, 4.0);
        let label_size = (self.font_size * self.zoom).clamp(10.0, 14.0);
        let names = &self.state.settings.files;
        // L1-L3 show the name, L4 fades it out (0.04 → 0.01), L5 hides it.
        let label_alpha = LodLevel::header_alpha(self.zoom);
        if !cards && names.show_names && label_alpha > 0.0 {
            draw_fitted_label(
                painter,
                node.file_name(),
                label_anchor,
                egui::Align2::CENTER_BOTTOM,
                screen_rect.width(),
                label_size,
                FILE_NAME_MIN_PX,
                theme.text_secondary.gamma_multiply(label_alpha),
            );
        }

        // Sticky label: once the top of a node scrolls off, its name stays
        // on the canvas top as a pill while the node is still in view.
        // Skipped on nodes too narrow to hold a readable pill.
        if names.show_names
            && label_alpha > 0.0
            && screen_rect.width() >= 60.0
            && screen_rect.top() < canvas_rect.top() + 4.0
            && screen_rect.bottom() > canvas_rect.top() + 36.0
        {
            let x = clamp_or_mid(screen_rect.center().x, canvas_rect.left() + 60.0, canvas_rect.right() - 60.0);
            let x = clamp_or_mid(x, screen_rect.left() + 30.0, screen_rect.right() - 30.0);
            let galley = painter.layout_no_wrap(
                node.file_name().to_string(),
                egui::FontId::proportional(12.0),
                theme.text_primary.gamma_multiply(label_alpha),
            );
            let size = galley.size() + egui::vec2(16.0, 6.0);
            let pill = egui::Rect::from_center_size(egui::pos2(x, canvas_rect.top() + 6.0 + size.y * 0.5), size);
            painter.rect_filled(pill, size.y * 0.5, theme.control_bg.gamma_multiply(label_alpha));
            painter.rect_stroke(pill, size.y * 0.5, egui::Stroke::new(1.0_f32, theme.node_border), egui::StrokeKind::Inside);
            painter.galley(pill.min + egui::vec2(8.0, 3.0), galley, theme.text_primary);
        }
    }

    /// Far away: solid block only — the floating label above is the name.
    /// L5 fills the whole node with the semantic color: selection or diff.
    /// From L3 on the CST tint is the node's embedded minimap.
    fn paint_far_block(&self, painter: &egui::Painter, node: &FileNode, screen_rect: egui::Rect, selected: bool, border_color: egui::Color32) {
        let (look, zoom, lod) = (self.look, self.zoom, self.lod);
        let rounding = look.node_rounding.px(zoom);
        let fill = if !lod.semantic_fill() {
            look.node_bg
        } else if selected {
            semantic_selected()
        } else if self.state.changes.is_changed(&node.path) {
            semantic_diff()
        } else if self.search_hits.contains(&node.path) {
            semantic_found()
        } else {
            look.node_bg
        };
        painter.rect_filled(screen_rect, rounding, fill);
        painter.rect_stroke(
            screen_rect,
            rounding,
            egui::Stroke::new(self.border_width(selected), border_color),
            egui::StrokeKind::Outside,
        );
        if shows_tint(self.state, lod, node, false) {
            let origin = egui::pos2(
                screen_rect.left() + CODE_PAD_X * zoom,
                screen_rect.top() + (HEADER_HEIGHT + CODE_PADDING) * zoom,
            );
            let clip = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
            let items = self.state.cst.tint(node.id);
            let (line_h, char_w) = (line_height(self.font_size) * zoom, code_char_width(self.font_size * zoom));
            paint_cst_tint(&clip, items, &self.state.settings.cst, lod, origin, line_h, char_w, None);
        }
    }

    fn border_width(&self, selected: bool) -> f32 {
        if selected { self.look.selected_stroke } else { self.look.node_stroke }.px(self.zoom)
    }

    /// The node's background and border, the folded corner and title band of
    /// a file drawn as cards. Returns the band at the top of the body, where
    /// the header bar used to sit.
    fn paint_file_frame(
        &self,
        painter: &egui::Painter,
        node: &FileNode,
        screen_rect: egui::Rect,
        selected: bool,
        border_color: egui::Color32,
        cards: bool,
    ) -> egui::Rect {
        let zoom = self.zoom;
        let rounding = self.look.node_rounding.px(zoom);
        painter.rect_filled(screen_rect, rounding, self.look.node_bg);
        painter.rect_stroke(
            screen_rect,
            rounding,
            egui::Stroke::new(self.border_width(selected), border_color),
            egui::StrokeKind::Outside,
        );
        if cards {
            // The folded corner of a file card.
            crate::canvas::card_style::paint_file_fold(painter, screen_rect, zoom, crate::canvas::scope_palette::file_fold());
        }

        // Reserve the top of the body as padding (where the header bar used to sit),
        // so code lines line up with the edge anchors driven by HEADER_HEIGHT.
        let header_rect = egui::Rect::from_min_size(
            screen_rect.left_top(),
            egui::vec2(screen_rect.width(), HEADER_HEIGHT * zoom),
        );
        if cards && self.state.settings.files.show_names && header_rect.height() >= MIN_LABEL_PX + 2.0 {
            let header = painter.with_clip_rect(header_rect.intersect(painter.clip_rect()));
            header.rect_filled(header_rect, 0.0, scope_palette(Hue::File).well);
            let title = crate::ui::tokens::LevelGeometry::for_mode(self.mode).file_title_px(zoom, MIN_LABEL_PX);
            crate::canvas::card_style::paint_file_header(&header, header_rect, title, zoom, node.file_name());
        }
        header_rect
    }

    /// The cards of the file, marked by the open trace or else by the
    /// selection and the Changes panel.
    fn paint_cards(&self, code_clip: &egui::Painter, node: &FileNode, screen_rect: egui::Rect) {
        let no_lines = HashSet::new();
        let pointer = self.state.hover_screen.filter(|at| screen_rect.contains(*at));
        let traced_lines = self.trace.as_ref().map(|trace| trace.lines_of(node.id));
        let changed = self.changed_cards.get(&node.id);
        // An exact isolation veils what did not change in the files it keeps.
        let changed_lines: Option<HashSet<usize>> = (self.state.structure.isolate == ui::structure_panel::Isolate::Exact)
            .then(|| changed.map(|lines| lines.keys().copied().collect()).unwrap_or_default());
        let marks = match &self.trace {
            Some(trace) => CardMarks {
                related: traced_lines.as_ref(),
                traced: trace.primary.filter(|mark| mark.node == node.id && mark.lines.is_some()).map(|mark| mark.decl_line),
                focused: trace.focus.filter(|mark| mark.node == node.id).map(|mark| mark.decl_line),
                changed,
            },
            None => CardMarks {
                related: self.related.as_ref().map(|lines| lines.get(&node.id).unwrap_or(&no_lines)).or(changed_lines.as_ref()),
                changed,
                ..Default::default()
            },
        };
        self.blocks.paint(code_clip, node.id, semantic_area(self.state, node), self.state.selection.symbols(), pointer, marks);
    }

    /// A file at Architecture and at Package: a card with a title band
    /// (icon, name, `file`) and, at Package, its ghosts under it.
    fn draw_semantic_file_card(&self, painter: &egui::Painter, node: &FileNode, rect: egui::Rect, border: egui::Color32, zoom: f32) {
        painter.rect_filled(rect, 2.0, self.look.node_bg);
        let label_size = crate::ui::tokens::LevelGeometry::for_mode(self.mode).file_title_px(zoom, MIN_LABEL_PX).min(14.0);
        let header = egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), label_size * 1.4 + 6.0 * zoom));
        let titled = rect.height() >= header.height();
        if titled {
            let clip = painter.with_clip_rect(header.intersect(painter.clip_rect()));
            clip.rect_filled(header, 2.0, scope_palette(Hue::File).well);
            crate::canvas::card_style::paint_file_header(&clip, header, label_size, zoom, node.file_name());
        }
        painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
        if self.mode == CanvasMode::Package {
            let top = if titled { header.bottom() } else { rect.top() };
            self.draw_construct_ghosts(painter, node, egui::Rect::from_min_max(egui::pos2(rect.left(), top), rect.max).shrink(1.0), zoom);
        }
    }

    /// Package: the Module cards of the file as ghosts in `body`, the part of
    /// its card under the title: a rectangle in the hue of each card, two
    /// levels deep, and a thin strip for the lines in no card. No text.
    fn draw_construct_ghosts(&self, painter: &egui::Painter, node: &FileNode, body: egui::Rect, zoom: f32) {
        let Some((cards, wells, size)) = self.blocks.module_shapes(node.id) else {
            return;
        };
        // The Module layout, scaled to fit the body as it is: its columns
        // and lanes keep their proportions.
        let rows = size.y;
        let aspect = size.x / (rows * line_height(self.font_size)).max(1.0);
        let width = body.width().min(body.height() * aspect);
        let body = egui::Rect::from_min_size(body.min, egui::vec2(width, width / aspect.max(1e-3)));
        let stroke = (zoom * 6.0).clamp(0.5, 1.0);
        let file = scope_palette(Hue::File);
        for ghost in package_ghosts(&cards, wells, rows, body) {
            match ghost.hue.map(scope_palette) {
                Some(palette) if !ghost.strip => {
                    painter.rect(ghost.rect, 1.0, palette.bg, egui::Stroke::new(stroke, palette.border), egui::StrokeKind::Inside);
                }
                _ => {
                    painter.rect_filled(ghost.rect, 0.0, file.border);
                }
            }
        }
    }
}

/// Whether file `node` is drawn as its cards: at Module and Code, once its
/// cards are worked out.
fn file_cards(mode: CanvasMode, blocks: &SemanticCache, node: u64) -> bool {
    matches!(mode, CanvasMode::Code | CanvasMode::Module) && blocks.has_blocks(node)
}

/// Whether a file node in view is painted with its CST tint: when it is not
/// drawn as cards, has code, and the tint is on at this zoom (L2 down).
fn shows_tint(state: &AppState, lod: LodLevel, node: &FileNode, cards: bool) -> bool {
    !cards && state.settings.cst.show_canvas && lod.cst_base_alpha() > 0.0 && !node.content.is_empty()
}

/// L5 fill of a selected node (`#AED6FF`, the selected edge color).
fn semantic_selected() -> egui::Color32 {
    let [r, g, b] = crate::edges::style::SELECTED_COLOR.map(|c| (c * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, 90)
}
/// L5 fill of a node with working-tree changes (added green `#4CD964`).
fn semantic_diff() -> egui::Color32 {
    let [r, g, b] = crate::edges::style::ADDED_COLOR.map(|c| (c * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, 80)
}

/// L5 fill of a node with a result of the Search panel (the amber of a
/// reference, `#FBBF24`).
fn semantic_found() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(0xFB, 0xBF, 0x24, 80)
}

/// For each file, the lines the selected cards and their wires are on: a
/// card that holds none of them is not part of what is being read and is
/// drawn veiled. `None` when no card is selected.
fn related_lines(state: &AppState) -> Option<HashMap<u64, HashSet<usize>>> {
    let selection = &state.selection;
    if selection.symbols().is_empty() || !matches!(state.canvas_mode(), CanvasMode::Code | CanvasMode::Module) {
        return None;
    }
    let mut lines: HashMap<u64, HashSet<usize>> = HashMap::new();
    for symbol in selection.symbols() {
        lines.entry(symbol.node_id).or_default().insert(symbol.span.start);
    }
    for edge in state.edge_store.all_edges().filter(|edge| edge.is_selected(selection)) {
        for (node, span) in [(edge.source_node, edge.source_span), (edge.target_node, edge.target_span)] {
            if let Some(span) = span {
                lines.entry(node).or_default().insert(span.start);
            }
        }
    }
    Some(lines)
}
