//! The code area of a file node drawn as its source (or as cards at Code):
//! the marks under the code, then the code itself.

use std::collections::HashMap;

use super::{shows_tint, FileFrame};
use crate::app::level::code_rows;
use crate::canvas::code_text::{
    code_char_width, draw_code_bars, draw_code_text, draw_line_numbers, name_x_range, paint_cst_tint, paint_long_file_marker,
    paint_projected_bars, paint_projected_code,
};
use crate::canvas::semantic::CodeRows;
use crate::edges::ports::{Port, PortSide};
use crate::highlight::palette::HighlightedLine;
use crate::nodes::file_node::{FileNode, GUTTER_RIGHT};
use crate::nodes::lod::RenderMode;
use crate::ui;

impl FileFrame<'_> {
    /// The code of a file drawn as its source (or as cards at Code): the
    /// marks under it, the text or bars, and the "Long file" row.
    pub(super) fn paint_code_area(&self, code: &Code<'_>, ports: &HashMap<u64, Vec<Port>>, pin_marks: &mut Vec<ui::pin_overlay::PinMark>) {
        let (node, zoom, lod) = (code.node, self.zoom, self.lod);
        // Base tint of the CST by role, from L2 down (L1 only paints what
        // is hovered or selected).
        if shows_tint(self.state, lod, node, code.cards) {
            let char_w = code_char_width(self.font_size * zoom);
            let items = self.state.cst.tint(node.id);
            paint_cst_tint(code.clip, items, &self.state.settings.cst, lod, code.origin, code.line_h, char_w, None);
        }

        // Under the code text: the statements joined by the edges of the
        // selected nodes, the lines of the CST or LSP row under the
        // pointer, and the line of the last reference jumped to.
        let rows = code_rows(self.state, self.blocks, node);
        self.paint_port_rows(code, &rows, ports);
        self.paint_edge_highlights(code, &rows);
        self.paint_trace_site(code, &rows);
        self.paint_top_level_highlights(code, &rows);
        self.paint_cst_marks(code, &rows);
        self.paint_pointer_lines(code, &rows);

        // Pinned symbol graphs: blocks and name marks under the code.
        if !self.state.lsp.pins.is_empty() && lod.draws_code() {
            ui::pin_overlay::paint_node(
                Some(code.clip), self.state.lsp.pins.pins(), node.id, &node.path, &node.content,
                &rows, code_char_width(self.font_size * zoom), pin_marks,
            );
        }

        // The line under the pointer gets a faint band across its row.
        if lod.render_mode() == RenderMode::Text
            && let Some(pointer) = self.state.hover_screen
            && code.screen_rect.contains(pointer)
            && let Some(line) = rows.line_at(pointer)
            && let Some(band) = rows.row(line)
        {
            code.clip.rect_filled(band, 0.0, egui::Color32::from_white_alpha(10));
        }

        self.paint_code(code, &rows);

        // A long file ends with a clickable row; the cut-off lines'
        // edges and symbols attach to it.
        if node.marker_row().is_some() {
            let y = code.origin.y + node.marker_offset() * code.line_h;
            paint_long_file_marker(code.clip, node, code.screen_rect, y, code.line_h, self.font_size * zoom, self.theme());
        }
    }

    /// Port rows: a band across each connected line, in the port's
    /// import/symbol color, brighter when it carries the selection.
    fn paint_port_rows(&self, code: &Code<'_>, rows: &CodeRows<'_>, ports: &HashMap<u64, Vec<Port>>) {
        for port in ports.get(&code.node.id).into_iter().flatten() {
            if let Some(rect) = rows.row(port.line) {
                paint_endpoint_rect(code.clip, rect, port.side, port.emphasized);
            }
        }
    }

    /// Edge highlights: block + left border + optional name highlight.
    fn paint_edge_highlights(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        let Some(highlights) = self.edge_spans.get(&code.node.id) else { return };
        let (zoom, font_px) = (self.zoom, self.font_size * self.zoom);
        for hl in highlights {
            let color = self.state.edge_style.kind_color(&hl.label);
            paint_marked_range(code.clip, rows, hl.span.start, hl.span.end, color, (0.07, 0.85), zoom);
            let name_x = hl.name_span.filter(|ns| ns.line < code.node.visible_lines()).and_then(|ns| {
                let spans = code.lines.get(ns.line)?;
                let x = name_x_range(code.clip, self.lod, spans, ns.start_byte, ns.end_byte, font_px, self.look)?;
                Some((ns.line, x))
            });
            if let Some((line, (x0, x1))) = name_x
                && let Some(row) = rows.row(line) {
                let origin = rows.text_origin(row);
                let y = origin.y;
                let name_rect = egui::Rect::from_min_max(
                    egui::pos2(origin.x + x0, y),
                    egui::pos2(origin.x + x1, y + code.line_h),
                );
                code.clip.rect_filled(name_rect.intersect(row), 1.5, color.gamma_multiply(0.30));
            }
        }
    }

    /// The call site the trace tray is on: a gold band on its line, and a
    /// callout over the name used there.
    fn paint_trace_site(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        let (node, zoom) = (code.node, self.zoom);
        let trace = self.trace.as_ref();
        let Some((_, line)) = trace.and_then(|trace| trace.site).filter(|site| site.0 == node.id) else { return };
        let Some(rect) = rows.row(line) else { return };
        // Gold is the trail's; a place read through a picked caller
        // or dependency is in the color of the relative focus.
        let tokens = crate::ui::tokens::tokens();
        let gold = if trace.is_some_and(|trace| trace.relative) { tokens.relative } else { tokens.trace_gold };
        code.clip.rect_filled(rect, 0.0, gold.gamma_multiply(0.18));
        code.clip.rect_filled(egui::Rect::from_min_size(rect.left_top(), egui::vec2(3.0 * zoom, rect.height())), 0.0, gold);
        // The callout: a box over the name that is used there, and a
        // beam from it to the edge of the line the traced card is on
        // the side of, where the gold wire leaves.
        let callout = trace.and_then(|trace| {
            let (start, end) = trace.site_name?;
            let (x0, x1) = name_x_range(code.clip, self.lod, code.lines.get(line)?, start, end, self.font_size * zoom, self.look)?;
            let origin = rows.text_origin(rect);
            let pad = 2.0 * zoom;
            let name = egui::Rect::from_min_max(egui::pos2(origin.x + x0 - pad, rect.top() + zoom), egui::pos2(origin.x + x1 + pad, rect.bottom() - zoom));
            let look = if trace.relative { crate::ui::tokens::Callout::Relative } else { crate::ui::tokens::Callout::Focus };
            let traced_right = trace.primary.and_then(|mark| self.state.node_store.get_file(mark.node)).is_some_and(|other| other.id != node.id && other.position.x > node.position.x);
            Some((name, look, traced_right))
        });
        if let Some((name, look, traced_right)) = callout {
            let (fill, stroke) = look.colors();
            let stroke = egui::Stroke::new(1.0_f32.max(zoom), stroke);
            code.clip.rect(name.intersect(rect), 2.0 * zoom, fill, stroke, egui::StrokeKind::Inside);
            let y = name.center().y;
            let (from, to) = if traced_right { (name.right(), rect.right()) } else { (name.left(), rect.left() + 3.0 * zoom) };
            if (to - from).abs() > 1.0 {
                code.clip.line_segment([egui::pos2(from, y), egui::pos2(to, y)], stroke);
            }
        }
    }

    /// File nodes › "Highlight top-level symbols".
    fn paint_top_level_highlights(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        let Some(ranges) = self.state.top_level_highlights.get(&code.node.id) else { return };
        for &(start, end) in ranges {
            paint_marked_range(code.clip, rows, start, end, self.theme().accent, (0.08, 0.7), self.zoom);
        }
    }

    /// CST panel: the nodes at the selection's edge ends, outlined, and a
    /// hovered row's ancestors (Single Hover Symbol off).
    fn paint_cst_marks(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        if !self.state.settings.cst.show_canvas {
            return;
        }
        let (node, cst) = (code.node, &self.state.cst);
        for &(hover, color) in &cst.mapping_hover {
            if hover.node_id != node.id {
                continue;
            }
            rows.each_range(hover.start_line, hover.end_line, |rect| {
                code.clip.rect_filled(rect, 0.0, color.gamma_multiply(0.25));
            });
        }
        for &(start, end) in cst.edge_nodes.get(&node.id).map(Vec::as_slice).unwrap_or(&[]) {
            rows.each_range(start, end, |rect| {
                code.clip.rect_stroke(
                    rect.shrink(1.0),
                    2.0,
                    egui::Stroke::new(1.5_f32, CST_EDGE_NODE_COLOR.gamma_multiply(0.9)),
                    egui::StrokeKind::Inside,
                );
            });
        }
        if cst.hovered.is_some_and(|h| h.node_id == node.id) {
            // The hovered row is level 0; its ancestors fade by nesting:
            // [1, .5, .25, .12] of the hover tint.
            let chain = &cst.hover_ancestors;
            for (index, &(start, end)) in chain.iter().enumerate() {
                let level = chain.len() - index;
                let opacity = crate::analysis::cst_style::hover_nesting_opacity(level);
                rows.each_range(start, end, |rect| {
                    code.clip.rect_filled(rect, 0.0, self.theme().selection.gamma_multiply(0.25 * opacity));
                });
            }
        }
    }

    /// CST/LSP hover highlights and the reference-jump target.
    fn paint_pointer_lines(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        let state = self.state;
        let lsp_target = state.lsp.target.filter(|t| state.selection.primary == Some(t.node_id));
        let show_cst = state.settings.cst.show_canvas;
        let pointer_lines = [
            state.cst.hovered.filter(|_| show_cst).map(|h| (h.node_id, h.start_line, h.end_line, 0.25)),
            state.lsp.hovered.map(|h| (h.node_id, h.start_line, h.end_line, 0.25)),
            lsp_target.map(|t| (t.node_id, t.start_line, t.end_line, 0.4)),
        ];
        for (_, start, end, alpha) in pointer_lines.into_iter().flatten().filter(|h| h.0 == code.node.id) {
            rows.each_range(start, end, |rect| {
                code.clip.rect_filled(rect, 0.0, self.theme().selection.gamma_multiply(alpha));
            });
        }
    }

    /// The code itself: text with line numbers close up, token bars farther
    /// out, each line in its card's row when the file is drawn as cards.
    fn paint_code(&self, code: &Code<'_>, rows: &CodeRows<'_>) {
        let (zoom, look) = (self.zoom, self.look);
        let font_px = self.font_size * zoom;
        match self.lod.render_mode() {
            RenderMode::Text if rows.projected.is_some() => {
                paint_projected_code(code.clip, code.lines, rows, font_px, look);
            }
            RenderMode::Text => {
                draw_line_numbers(
                    code.clip,
                    code.lines.len(),
                    egui::pos2(code.screen_rect.left() + GUTTER_RIGHT * zoom, code.origin.y),
                    code.line_h,
                    font_px,
                    look,
                );
                draw_code_text(code.clip, code.lines, code.origin, code.line_h, font_px, look)
            }
            RenderMode::Minimap if rows.projected.is_some() => {
                paint_projected_bars(code.clip, code.lines, rows, font_px, look);
            }
            RenderMode::Minimap => {
                draw_code_bars(code.clip, code.lines, code.origin, code.line_h, font_px, zoom, look)
            }
            RenderMode::None => (),
        }
    }
}

/// The code area of one file node in a frame.
pub(super) struct Code<'a> {
    /// Paints clipped to the node.
    pub(super) clip: &'a egui::Painter,
    pub(super) node: &'a FileNode,
    pub(super) screen_rect: egui::Rect,
    /// Where the first line of code starts on the screen.
    pub(super) origin: egui::Pos2,
    pub(super) line_h: f32,
    /// The highlighted lines drawn; none when the zoom draws no code.
    pub(super) lines: &'a [HighlightedLine],
    /// The file is drawn as cards (at Code).
    pub(super) cards: bool,
}

/// A marked range of lines: a faint fill across each of its rows and a
/// stronger 2-px border on their left. `alphas` are the fill's and the border's.
fn paint_marked_range(painter: &egui::Painter, rows: &CodeRows<'_>, start: usize, end: usize, color: egui::Color32, alphas: (f32, f32), zoom: f32) {
    rows.each_range(start, end, |rect| {
        painter.rect_filled(rect, 0.0, color.gamma_multiply(alphas.0));
        let border = egui::Rect::from_min_size(rect.left_top(), egui::vec2(2.0 * zoom, rect.height()));
        painter.rect_filled(border, 0.0, color.gamma_multiply(alphas.1));
    });
}

/// Outline of the CST node at a selected edge's end (CST panel).
const CST_EDGE_NODE_COLOR: egui::Color32 = egui::Color32::from_rgb(0x8b, 0xd5, 0xa6);

/// The endpoint rectangle of a connected line: alpha .05 at the border the
/// edge leaves from or enters through, fading to 0 across 75% of the node,
/// with a .25 stroke on that border (right for an import, left for an export).
fn paint_endpoint_rect(painter: &egui::Painter, row: egui::Rect, side: PortSide, emphasized: bool) {
    let boost = if emphasized { 2.0 } else { 1.0 };
    let base = crate::edges::style::MARKER_COLOR;
    let with = |a: f32| base.gamma_multiply((a * boost).min(1.0));
    let span = row.width() * crate::edges::geometry::ENDPOINT_RECT_SPAN;
    let (near_x, far_x) = match side {
        PortSide::Right => (row.right(), row.right() - span),
        PortSide::Left => (row.left(), row.left() + span),
    };
    let (near, far) = (with(0.05), with(0.0));
    let mut mesh = egui::Mesh::default();
    for (x, color) in [(near_x, near), (far_x, far)] {
        for y in [row.top(), row.bottom()] {
            mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(x, y), uv: egui::epaint::WHITE_UV, color });
        }
    }
    mesh.indices.extend([0, 1, 3, 0, 3, 2]);
    painter.add(egui::Shape::mesh(mesh));
    painter.line_segment(
        [egui::pos2(near_x, row.top()), egui::pos2(near_x, row.bottom())],
        egui::Stroke::new(1.0_f32, with(0.25)),
    );
}
