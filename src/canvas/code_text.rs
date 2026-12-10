//! Painting and measuring the code inside a file node: syntax-colored text,
//! line numbers, the token bars of a zoomed-out file, the CST tint and the
//! "Long file" row. Nothing here reads the app's state: the callers pass the
//! rows, fonts and colors.

use std::collections::HashMap;

use crate::canvas::look::{CanvasLook, css_rgba};
use crate::canvas::semantic::CodeRows;
use crate::highlight::palette::HighlightedLine;
use crate::nodes::file_node::FileNode;
use crate::nodes::lod::{LodLevel, RenderMode};
use crate::ui::theme::Theme;

/// Approximate advance of one monospace glyph, as a fraction of font size.
const MONO_ADVANCE: f32 = 0.6;

/// Smallest font size, in screen pixels, at which a file name is drawn;
/// a name that only fits its node smaller than this is skipped.
pub(crate) const FILE_NAME_MIN_PX: f32 = 5.0;

/// Like `f32::clamp`, but returns the middle of the range instead of
/// panicking when `lo > hi` (a node or canvas too narrow for its margins).
pub(crate) fn clamp_or_mid(v: f32, lo: f32, hi: f32) -> f32 {
    if lo <= hi {
        v.clamp(lo, hi)
    } else {
        (lo + hi) * 0.5
    }
}

/// Draws `text` with a font no larger than `max_px`, shrunk to fit `max_width`.
/// Skips drawing when it would be too small to read.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_fitted_label(
    painter: &egui::Painter,
    text: &str,
    pos: egui::Pos2,
    align: egui::Align2,
    max_width: f32,
    max_px: f32,
    min_px: f32,
    color: egui::Color32,
) {
    let chars = text.chars().count().max(1) as f32;
    let px = max_px.min((max_width - 4.0) / (chars * MONO_ADVANCE));
    if px < min_px.max(1.0) {
        return;
    }
    // Proportional, as v2's file labels; the mono advance over-estimates
    // its width, so the fit stays conservative.
    painter.text(pos, align, text, egui::FontId::proportional(px), color);
}

/// Full LOD: the line numbers, right-aligned at `right_top.x`.
pub(crate) fn draw_line_numbers(
    painter: &egui::Painter,
    count: usize,
    right_top: egui::Pos2,
    line_h: f32,
    font_px: f32,
    look: &CanvasLook,
) {
    let font = line_number_font(look, font_px);
    let color = look.line_number;
    let rows = visible_code_rows(right_top.y, line_h, count, painter.clip_rect());
    for i in rows {
        painter.text(
            egui::pos2(right_top.x, right_top.y + i as f32 * line_h),
            egui::Align2::RIGHT_TOP,
            (i + 1).to_string(),
            font.clone(),
            color,
        );
    }
}

/// Full LOD: real syntax-highlighted text.
pub(crate) fn draw_code_text(
    painter: &egui::Painter,
    lines: &[HighlightedLine],
    origin: egui::Pos2,
    line_h: f32,
    font_px: f32,
    look: &CanvasLook,
) {
    let font = code_font(look, font_px);
    let rows = visible_code_rows(origin.y, line_h, lines.len(), painter.clip_rect());
    for (i, spans) in lines.iter().enumerate().take(rows.end).skip(rows.start) {
        let y = origin.y + i as f32 * line_h;
        let mut x = origin.x;
        for (style, text) in spans {
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                continue;
            }
            let rect = painter.text(
                egui::pos2(x, y),
                egui::Align2::LEFT_TOP,
                text,
                font.clone(),
                look.syntax.color(*style),
            );
            x += rect.width();
        }
    }
}

/// The code of a file drawn as cards: each line in the row its card gives
/// it, with no line numbers. A blank line between cards has a row of no
/// height and is not drawn.
pub(crate) fn paint_projected_code(painter: &egui::Painter, lines: &[HighlightedLine], rows: &CodeRows<'_>, font_px: f32, look: &CanvasLook) {
    for (line, spans) in lines.iter().enumerate() {
        let Some(row) = rows.row(line).filter(|row| row.height() >= 1.0 && painter.clip_rect().intersects(*row)) else { continue };
        let mut origin = rows.text_origin(row);
        let code = painter.with_clip_rect(egui::Rect::from_min_max(origin, row.max).intersect(painter.clip_rect()));
        for (style, token) in spans {
            let token = token.trim_end_matches(['\n', '\r']);
            if !token.is_empty() {
                let rect = code.text(origin, egui::Align2::LEFT_TOP, token, code_font(look, font_px), look.syntax.color(*style));
                origin.x += rect.width();
            }
        }
    }
}

/// The token bars of a file drawn as cards, zoomed out: the bars of each
/// line in the row its card gives it.
pub(crate) fn paint_projected_bars(painter: &egui::Painter, lines: &[HighlightedLine], rows: &CodeRows<'_>, font_px: f32, look: &CanvasLook) {
    let char_w = code_char_width(font_px);
    for (line, spans) in lines.iter().enumerate() {
        let Some(row) = rows.row(line).filter(|row| row.height() >= 1.0 && painter.clip_rect().intersects(*row)) else { continue };
        let origin = rows.text_origin(row);
        let bar_h = (row.height() - 2.0).max(1.0);
        let clipped = painter.with_clip_rect(row.intersect(painter.clip_rect()));
        line_bars(&clipped, spans, origin.x, origin.y + (row.height() - bar_h) * 0.5, char_w, bar_h, row.height() >= 4.0, look);
    }
}

pub(crate) fn paint_long_file_marker(
    painter: &egui::Painter,
    node: &FileNode,
    file: egui::Rect,
    y: f32,
    line_h: f32,
    font_px: f32,
    theme: &Theme,
) {
    let rect = egui::Rect::from_min_size(egui::pos2(file.left(), y), egui::vec2(file.width(), line_h));
    painter.rect_filled(rect, 0.0, theme.accent.gamma_multiply(0.14));
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0_f32, theme.accent.gamma_multiply(0.6)),
    );
    let hidden = node.line_count - node.code_lines();
    draw_fitted_label(
        painter, &format!("Long file · {hidden} more lines · click to expand"),
        rect.center(), egui::Align2::CENTER_CENTER, rect.width(),
        font_px.clamp(6.0, 13.0), 5.0, theme.text_primary,
    );
}

/// Paints the CST of one file as tinted rectangles: fill at the level's base
/// alpha times the type's fill alpha, and the type's border. Nodes the level
/// culls (`depth >= {2,2,2,3,3}` and fewer than `{1,1,1,100,100}` lines) and
/// hidden types are skipped. The alphas are the reference's, composited as
/// its page does (`css_rgba`): a region at 4% is a faint wash over the node,
/// and nested regions add up. With Semantic Nodes Only on, only the nodes the
/// Symbol Mapping lists are painted: a tinted region is a whole declaration
/// or statement, not every identifier and literal inside it stacked over it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cst_tint(
    painter: &egui::Painter,
    items: &[crate::ui::cst_panel::TintItem],
    settings: &crate::state::CstSettings,
    lod: LodLevel,
    origin: egui::Pos2,
    line_h: f32,
    char_w: f32,
    pointer: Option<egui::Pos2>,
) -> Option<(usize, egui::Rect)> {
    let clip = painter.clip_rect();
    let mut styles: HashMap<&str, crate::analysis::cst_style::CstTypeStyle> = HashMap::new();
    // The painted region under the pointer: the last one is the innermost,
    // because a node comes after the nodes that hold it.
    let mut hovered = None;
    for (index, item) in items.iter().enumerate() {
        if settings.semantic_only && !item.semantic {
            continue;
        }
        let lines = item.end_line + 1 - item.start_line;
        if lod.culls_cst(item.depth, lines) {
            continue;
        }
        let rect = egui::Rect::from_min_max(
            origin + egui::vec2(item.x0 as f32 * char_w, item.start_line as f32 * line_h),
            origin + egui::vec2(item.x1 as f32 * char_w, (item.end_line + 1) as f32 * line_h),
        );
        if !rect.intersects(clip) || rect.width() < 0.5 || rect.height() < 0.5 {
            continue;
        }
        let style = styles.entry(item.kind.as_str()).or_insert_with(|| settings.style_for(&item.kind));
        if !style.visible {
            continue;
        }
        if pointer.is_some_and(|at| rect.contains(at) && clip.contains(at)) {
            hovered = Some((index, rect));
        }
        let [r, g, b] = style.color;
        let alpha = (lod.cst_base_alpha() * style.fill_alpha).clamp(0.0, 1.0);
        let to_u8 = |a: f32| (a * 255.0).round() as u8;
        match style.fill {
            crate::analysis::cst_style::FillMode::Solid => {
                painter.rect_filled(rect, 0.0, css_rgba(r, g, b, to_u8(alpha)));
            }
            crate::analysis::cst_style::FillMode::Gradient => {
                let [r2, g2, b2] = style.color_end;
                let left = css_rgba(r, g, b, to_u8(alpha));
                let right = css_rgba(r2, g2, b2, to_u8(alpha));
                let mut mesh = egui::Mesh::default();
                let i = mesh.vertices.len() as u32;
                for (pos, color) in [
                    (rect.left_top(), left),
                    (rect.right_top(), right),
                    (rect.right_bottom(), right),
                    (rect.left_bottom(), left),
                ] {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color });
                }
                mesh.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
                painter.add(egui::Shape::mesh(mesh));
            }
        }
        let stroke_alpha = to_u8(style.stroke_alpha(alpha));
        if stroke_alpha > 0 && style.border_width > 0.0 {
            let [br, bg, bb] = style.border_color;
            let stroke = egui::Stroke::new(
                style.border_width.max(0.5),
                css_rgba(br, bg, bb, stroke_alpha),
            );
            let s = style.sides;
            if s.top { painter.line_segment([rect.left_top(), rect.right_top()], stroke); }
            if s.right { painter.line_segment([rect.right_top(), rect.right_bottom()], stroke); }
            if s.bottom { painter.line_segment([rect.left_bottom(), rect.right_bottom()], stroke); }
            if s.left { painter.line_segment([rect.left_top(), rect.left_bottom()], stroke); }
        }
    }
    hovered
}

/// Alpha of the minimap rectangles (`globalAlpha .4` in the reference).
const MINIMAP_ALPHA: f32 = 0.4;

/// Minified LOD: each token drawn as a colored bar (minimap style). When lines
/// get very thin, collapses to one bar per line to keep the shape count low.
pub(crate) fn draw_code_bars(
    painter: &egui::Painter,
    lines: &[HighlightedLine],
    origin: egui::Pos2,
    line_h: f32,
    font_px: f32,
    zoom: f32,
    look: &CanvasLook,
) {
    let char_w = code_char_width(font_px);
    // A bar is the line less two world pixels, so the gap between bars
    // shrinks with the zoom and the code stays a dense block far away.
    let bar_h = (line_h - 2.0 * zoom).max(1.0);
    let per_token = line_h >= 4.0;
    let rows = visible_code_rows(origin.y, line_h, lines.len(), painter.clip_rect());
    for (i, spans) in lines.iter().enumerate().take(rows.end).skip(rows.start) {
        let y = origin.y + i as f32 * line_h + (line_h - bar_h) * 0.5;
        line_bars(painter, spans, origin.x, y, char_w, bar_h, per_token, look);
    }
}

/// The bars of one line at `(x, y)`: one per token, or one for the whole
/// line when the line is too thin to tell tokens apart.
#[allow(clippy::too_many_arguments)]
fn line_bars(painter: &egui::Painter, spans: &HighlightedLine, x: f32, y: f32, char_w: f32, bar_h: f32, per_token: bool, look: &CanvasLook) {
    {
        let mut col = 0usize;
        let mut line_span: Option<(usize, usize, egui::Color32)> = None;
        for (style, text) in spans {
            let text = text.trim_end_matches(['\n', '\r']);
            let len = visual_width(text);
            let lead = visual_width(&text[..text.len() - text.trim_start().len()]);
            let trail = visual_width(&text[text.trim_end().len()..]);
            let (start, end) = (col + lead, col + len - trail);
            col += len;
            if end <= start {
                continue;
            }
            let color = look.syntax.color(*style).gamma_multiply(MINIMAP_ALPHA);
            if per_token {
                bar(painter, x, y, start, end, char_w, bar_h, color);
            } else {
                line_span = Some(match line_span {
                    Some((s, _, c)) => (s, end, c),
                    None => (start, end, color),
                });
            }
        }
        if let Some((s, e, c)) = line_span {
            bar(painter, x, y, s, e, char_w, bar_h, c);
        }
    }
}

/// Files retain all their rows; only painting is restricted to the viewport.
fn visible_code_rows(top: f32, line_h: f32, count: usize, clip: egui::Rect) -> std::ops::Range<usize> {
    if line_h <= 0.0 { return 0..0 }
    let start = (((clip.top() - top) / line_h).floor().max(0.0) as usize).min(count);
    let end = (((clip.bottom() - top) / line_h).ceil().max(0.0) as usize).min(count);
    start..end.max(start)
}

#[allow(clippy::too_many_arguments)]
fn bar(
    painter: &egui::Painter,
    x0: f32,
    y: f32,
    start: usize,
    end: usize,
    char_w: f32,
    h: f32,
    color: egui::Color32,
) {
    let rect = egui::Rect::from_min_size(
        egui::pos2(x0 + start as f32 * char_w, y),
        egui::vec2((end - start) as f32 * char_w, h),
    );
    painter.rect_filled(rect, 0.0, color);
}

/// Column width of `s`, counting tabs as 4.
fn visual_width(s: &str) -> usize {
    s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Font of the code text inside a file node, for a node font size of
/// `font_px`. Everything that measures a glyph of the code asks for it here,
/// so a mark lines up with the text in either canvas mode.
pub(crate) fn code_font(look: &CanvasLook, font_px: f32) -> egui::FontId {
    egui::FontId::new(font_px, look.code_family.clone())
}

/// Font of the line numbers beside that code.
fn line_number_font(look: &CanvasLook, font_px: f32) -> egui::FontId {
    egui::FontId::new(font_px * 0.9, look.code_family.clone())
}

/// Approximate column width of the code font, as the minified bars use it.
pub(crate) fn code_char_width(font_px: f32) -> f32 {
    font_px * MONO_ADVANCE
}

/// Horizontal range, relative to the code origin, of bytes `start..end` of a
/// highlighted line as the current LOD draws it: measured span by span with
/// the real code font at full LOD (the same layout as [`draw_code_text`]),
/// in bar columns when minified. `None` when the range is not in the line.
pub(crate) fn name_x_range(
    painter: &egui::Painter,
    lod: LodLevel,
    spans: &HighlightedLine,
    start: usize,
    end: usize,
    font_px: f32,
    look: &CanvasLook,
) -> Option<(f32, f32)> {
    let char_w = code_char_width(font_px);
    let width = |s: &str| -> f32 {
        let s = s.trim_end_matches(['\n', '\r']);
        if s.is_empty() {
            return 0.0;
        }
        match lod.render_mode() {
            RenderMode::Text => painter
                .layout_no_wrap(s.to_string(), code_font(look, font_px), egui::Color32::PLACEHOLDER)
                .size()
                .x,
            _ => visual_width(s) as f32 * char_w,
        }
    };
    let x0 = x_at_byte(spans, start, &width)?;
    let x1 = x_at_byte(spans, end, &width)?;
    (x1 > x0).then_some((x0, x1))
}

/// x offset of byte `at` of the line made of `spans`: the width of every
/// span before it plus the part of the span it falls in. `None` when `at`
/// is past the line or not on a char boundary.
fn x_at_byte(spans: &HighlightedLine, at: usize, width: &dyn Fn(&str) -> f32) -> Option<f32> {
    let mut x = 0.0;
    let mut offset = 0;
    for (_, text) in spans {
        if at <= offset + text.len() {
            return Some(x + width(text.get(..at - offset)?));
        }
        x += width(text);
        offset += text.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::semantic::CanvasMode;

    #[test]
    fn clamp_or_mid_never_panics_on_inverted_bounds() {
        assert_eq!(clamp_or_mid(5.0, 0.0, 10.0), 5.0);
        assert_eq!(clamp_or_mid(-3.0, 0.0, 10.0), 0.0);
        assert_eq!(clamp_or_mid(99.0, 0.0, 10.0), 10.0);
        // Bounds from the reported panic: a ~15 px wide node, zoomed out.
        let x = clamp_or_mid(1396.0, 1418.4248, 1374.0844);
        assert!((x - 1396.2546).abs() < 0.01, "got {x}");
    }

    #[test]
    fn only_viewport_rows_are_painted_without_truncating_the_file() {
        let clip = egui::Rect::from_min_max(egui::pos2(0.0, 1000.0), egui::pos2(700.0, 1100.0));
        assert_eq!(visible_code_rows(0.0, 10.0, 10000, clip), 100..110);
        assert_eq!(visible_code_rows(0.0, 10.0, 105, clip), 100..105);
    }

    #[test]
    fn visual_width_counts_tabs_as_four_columns() {
        assert_eq!(visual_width(""), 0);
        assert_eq!(visual_width("abc"), 3);
        assert_eq!(visual_width("\tx"), 5);
        assert_eq!(visual_width("\t\t"), 8);
        assert_eq!(visual_width("olá"), 3, "counts chars, not bytes");
    }

    #[test]
    fn x_at_byte_sums_spans_before_the_byte_and_part_of_its_span() {
        let style = crate::highlight::palette::Paint::Class(crate::highlight::palette::TokenClass::Text);
        let line: HighlightedLine = vec![
            (style, "pub ".into()),
            (style, "struct".into()),
            (style, " Café {\n".into()),
        ];
        let cols = |s: &str| visual_width(s.trim_end_matches(['\n', '\r'])) as f32;
        assert_eq!(x_at_byte(&line, 0, &cols), Some(0.0));
        assert_eq!(x_at_byte(&line, 4, &cols), Some(4.0), "span boundary");
        assert_eq!(x_at_byte(&line, 6, &cols), Some(6.0), "inside a span");
        assert_eq!(x_at_byte(&line, 11, &cols), Some(11.0));
        assert_eq!(x_at_byte(&line, 16, &cols), Some(15.0), "é is one column, two bytes");
        assert_eq!(x_at_byte(&line, 15, &cols), None, "not a char boundary");
        assert_eq!(x_at_byte(&line, 99, &cols), None, "past the line");
    }

    #[test]
    fn name_mark_lines_up_with_the_drawn_glyphs() {
        let style = crate::highlight::palette::Paint::Class(crate::highlight::palette::TokenClass::Text);
        let text = "    pub struct SpatialCodingApp {\n";
        let line: HighlightedLine = ["    ", "pub", " ", "struct", " ", "SpatialCodingApp", " {\n"]
            .into_iter()
            .map(|s| (style, s.to_string()))
            .collect();
        let (start, end) = (15, 31);
        let font_px = 23.0;
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = egui::Painter::new(ctx.clone(), egui::LayerId::background(), egui::Rect::EVERYTHING);
            // A bare context has no registered code font until installation.
            let look = CanvasLook::for_mode(CanvasMode::Code);
            let (x0, x1) = name_x_range(&painter, LodLevel::L1, &line, start, end, font_px, look).unwrap();
            let galley = painter.layout_no_wrap(text.trim_end().to_string(), code_font(look, font_px), egui::Color32::WHITE);
            // Whole-line glyphs snap to pixels while the drawn spans are
            // summed, so allow 1 px; the old 0.6-advance guess was ~40 px off.
            let glyph_x = |i| galley.pos_from_ccursor(egui::text::CCursor::new(i)).min.x;
            assert!((x0 - glyph_x(start)).abs() <= 1.0, "start {x0} vs glyph {}", glyph_x(start));
            assert!((x1 - glyph_x(end)).abs() <= 1.0, "end {x1} vs glyph {}", glyph_x(end));
        });
    }
}
