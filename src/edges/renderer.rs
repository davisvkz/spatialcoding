use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use std::collections::HashSet;

use crate::analysis::dependencies::LineSpan;
use crate::canvas::viewport::Viewport;
use crate::edges::edge_store::{EdgeChange, EdgeKind, EdgeStore, EdgeVisibility, NameSpan};
use crate::edges::geometry::{self, bezier_points, cubic};
use crate::edges::ports::{PortSide, SOURCE_SIDE, TARGET_SIDE};
use crate::edges::style::{self, EdgeStyle, EdgeStyleConfig, OpacityMode};
use crate::edges::wires::{self, WireColors, WireKind};
use crate::nodes::file_node::{FileNode, HEADER_HEIGHT};
use crate::nodes::lod::LodLevel;
use crate::nodes::node_store::NodeStore;
use crate::nodes::selection::Selection;

/// Presentation options for edges, apart from their shared visibility policy.
#[derive(Default)]
pub struct CollapseRouting {
    pub merge: bool,
    /// Module routes wires across the scope cards instead of behind the file.
    pub over_cards: bool,
    /// LSP "Dim Dependency Edges": while a symbol is active, edges not
    /// linked to it keep only `1 - dim` of their opacity.
    pub symbol_dim: Option<f32>,
    /// The wires of the semantic levels (see [`wires`]); `None` draws the
    /// classic edges.
    pub wires: Option<WireContext>,
}

/// What the wires of a semantic level need to know about the frame.
#[derive(Default, Clone)]
pub struct WireContext {
    /// The nodes on the screen a wire must not cross (files, or at
    /// Architecture the folder cards).
    pub obstacles: Vec<Rect>,
    /// The edges that sit on a cycle between constructs.
    pub cycles: HashSet<u64>,
    /// How many edges there are, to thin the stroke when there are very many.
    pub wire_count: usize,
}

/// An edge end after collapse routing: a shown file or a collapsed folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum EndKey {
    File(u64),
    Folder(u64),
}

/// Visible pixel length under which an edge is dropped: `hide_short_pct=1.0`
/// hides edges shorter than this many pixels on screen.
const MIN_VISIBLE_LEN_PX: f32 = 40.0;

/// While something is selected, an edge off it keeps this share of its
/// depth opacity (the reference fades the rest of the web).
const UNCONNECTED_RATIO: f32 = 0.57;

/// Sampling of a curve into pieces: stroke pieces of a gradient edge.
const CURVE_SAMPLES: usize = 64;

/// Which side of the file nodes an edge is drawn on: the web below them,
/// the selection and highlighted backwards edges above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeLayer {
    Below,
    Above,
}

pub fn draw_edges(
    painter: &egui::Painter,
    edges: &EdgeStore,
    nodes: &NodeStore,
    viewport: &Viewport,
    config: &EdgeStyleConfig,
    selection: &Selection,
    node_width: f32,
    font_size: f32,
    symbol_rect: &mut dyn FnMut(&FileNode, NameSpan) -> Option<Rect>,
    projected_rect: &mut dyn FnMut(&FileNode, Option<LineSpan>) -> Option<Rect>,
    visibility: &EdgeVisibility,
    collapse: &CollapseRouting,
    layer: EdgeLayer,
) {
    let clip = painter.clip_rect();
    let zoom = viewport.zoom;
    let mut arrows: Vec<ArrowJob> = Vec::new();
    let lod = LodLevel::from_zoom(zoom);
    let min_len_px = config.hide_short_pct * MIN_VISIBLE_LEN_PX;
    let nothing_selected = selection.count() == 0 && selection.symbols().is_empty();
    let emphasize_selection = config.emphasizes_selection();
    // With ports on, edges end at the port on the node border (its line's
    // y on the facing side), the point `anchor` returns; otherwise they
    // touch the identifier glyphs.
    let glyph_ends = !config.show_ports && LodLevel::from_zoom(viewport.zoom).draws_code();

    // Edges merged into one per pair of ends, when a collapsed folder is one.
    let mut merged: HashSet<(bool, (EndKey, EndKey))> = HashSet::new();
    // Two passes, as v2: the dim web first, then the selection's edges on top.
    for connected_pass in [false, true] {
        for edge in edges.all_edges() {
            let is_connected = edge.is_selected(selection);
            let changes_highlight = config.highlight_changes && edge.change.is_changed();
            if (is_connected || changes_highlight) != connected_pass {
                continue;
            }
            if !edge.is_visible(config)
                || visibility.shares_proxy(edge.source_node, edge.target_node)
            {
                continue;
            }
            let (Some(src), Some(tgt)) = (
                nodes.get_file(edge.source_node),
                nodes.get_file(edge.target_node),
            ) else {
                continue;
            };
            let src_proxy = visibility.proxy(edge.source_node);
            let tgt_proxy = visibility.proxy(edge.target_node);
            let src_rect = visibility.endpoint_rect(src, node_width, font_size);
            let tgt_rect = visibility.endpoint_rect(tgt, node_width, font_size);
            let world_backwards = geometry::is_backwards(src_rect, tgt_rect);
            if !visibility.includes(
                edge,
                config,
                is_connected,
                world_backwards,
                (&src.path, &tgt.path),
            ) {
                continue;
            }

            let selected_edge = (emphasize_selection && is_connected) || changes_highlight;
            let backwards = config.highlight_reverse_layout && world_backwards;
            if (selected_edge || backwards || collapse.over_cards) != (layer == EdgeLayer::Above) {
                continue;
            }

            let (src_point, src_dir) = match src_proxy {
                Some(_) => box_anchor(src_rect, SOURCE_SIDE),
                None => anchor(src, src_rect, edge.source_span, SOURCE_SIDE, font_size),
            };
            let (tgt_point, tgt_dir) = match tgt_proxy {
                Some(_) => box_anchor(tgt_rect, TARGET_SIDE),
                None => anchor(tgt, tgt_rect, edge.target_span, TARGET_SIDE, font_size),
            };
            let src_glyphs = glyph_ends && src_proxy.is_none();
            let tgt_glyphs = glyph_ends && tgt_proxy.is_none();
            let projection = |rect, side| box_anchor(rect, side).0;

            let src_screen = edge
                .source_name_span
                .filter(|_| src_glyphs)
                .and_then(|name| symbol_rect(src, name))
                .map(|rect| glyph_anchor(rect, src_dir))
                .or_else(|| {
                    src_proxy
                        .is_none()
                        .then(|| projected_rect(src, edge.source_span))
                        .flatten()
                        .map(|rect| projection(rect, SOURCE_SIDE))
                })
                .unwrap_or_else(|| viewport.world_to_screen(src_point));
            let tgt_screen = edge
                .name_span
                .filter(|_| tgt_glyphs)
                .and_then(|name| symbol_rect(tgt, name))
                .map(|rect| glyph_anchor(rect, tgt_dir))
                .or_else(|| {
                    tgt_proxy
                        .is_none()
                        .then(|| projected_rect(tgt, edge.target_span))
                        .flatten()
                        .map(|rect| projection(rect, TARGET_SIDE))
                })
                .unwrap_or_else(|| viewport.world_to_screen(tgt_point));
            let edge_rect = egui::Rect::from_two_pos(src_screen, tgt_screen);
            if !clip.intersects(edge_rect) {
                continue;
            }

            if (tgt_screen - src_screen).length() < min_len_px {
                continue;
            }

            let mut factor = geometry::depth_opacity(
                config.opacity_mode,
                geometry::folder_distance(&src.path, &tgt.path),
            );
            if selected_edge {
                factor = 1.0;
            } else if !nothing_selected
                && emphasize_selection
                && config.opacity_mode == OpacityMode::Depth
            {
                factor *= UNCONNECTED_RATIO;
            }
            let mut alpha = (factor * 255.0).round() as u8;
            alpha = symbol_dimmed(alpha, is_connected, collapse.symbol_dim);
            if alpha < 2 {
                continue;
            }

            if collapse.merge && (src_proxy.is_some() || tgt_proxy.is_some()) {
                let key = |node, proxy: Option<(u64, Rect)>| {
                    proxy.map_or(EndKey::File(node), |(folder, _)| EndKey::Folder(folder))
                };
                let ends = (
                    key(edge.source_node, src_proxy),
                    key(edge.target_node, tgt_proxy),
                );
                if !merged.insert((connected_pass, ends)) {
                    continue;
                }
            }

            // Highlight overrides pick a fixed color that must stay readable
            // end to end, so they also turn the gradient off.
            let diff_color = if config.diff_colors {
                match edge.change {
                    EdgeChange::Added => Some(rgb(style::ADDED_COLOR)),
                    EdgeChange::Deleted => Some(rgb(style::REMOVED_COLOR)),
                    _ => None,
                }
            } else {
                None
            };
            let override_color = if diff_color.is_some() {
                diff_color
            } else if backwards && collapse.wires.is_none() {
                Some(rgb(if selected_edge {
                    style::SELECTED_BACKWARDS_COLOR
                } else {
                    style::BACKWARDS_COLOR
                }))
            } else if config.highlight_barrel && edge.kind == EdgeKind::Barrel {
                Some(rgb(config.barrel_color))
            } else if config.highlight_reexport && edge.kind == EdgeKind::ReExport {
                Some(rgb(config.reexport_color))
            } else {
                None
            };
            let base_color = override_color.unwrap_or_else(|| {
                if selected_edge {
                    rgb(config.selected_color)
                } else if lod >= LodLevel::L4 {
                    // Far out, thin edges turn into a quiet semantic tone.
                    rgb(style::SEMANTIC_FADE_COLOR)
                } else {
                    lightness(
                        rgb(config.relationships[edge.relationship.index()].color),
                        config.base_lightness,
                    )
                }
            });
            if let Some(context) = &collapse.wires {
                // The semantic levels: a wire is direct, a bridge or a cycle,
                // 2 px wide on the screen whatever the zoom. What is not part
                // of the selection is grey and half seen.
                let lowlight = !nothing_selected && emphasize_selection && !is_connected;
                let strength = symbol_dimmed(if lowlight { 128 } else { 255 }, is_connected, collapse.symbol_dim);
                if strength < 2 {
                    continue;
                }
                let curve = wires::direct_curve(src_screen, src_dir, tgt_screen, tgt_dir);
                let kind = wires::classify(
                    world_backwards || context.cycles.contains(&edge.id),
                    curve,
                    clip.width(),
                    &context.obstacles,
                );
                let colors = match (override_color, kind) {
                    (Some(color), _) => WireColors { start: color, end: color },
                    (None, _) if lowlight => WireColors::lowlight(),
                    (None, WireKind::Cycle) => WireColors::cycle(),
                    (None, _) => WireColors::normal(),
                };
                let width = wires::stroke_px(context.wire_count);
                let arrow_from = paint_wire(painter, kind, curve, src_screen, tgt_screen, colors, strength, width);
                if config.show_connection_markers {
                    let marker = style::MARKER_COLOR.gamma_multiply(0.5);
                    let line_h = crate::nodes::file_node::line_height(font_size);
                    let radius = |proxy: bool| geometry::marker_radius(line_h, proxy, zoom);
                    painter.circle_filled(src_screen, radius(src_proxy.is_some()), marker);
                    painter.circle_filled(tgt_screen, radius(tgt_proxy.is_some()), marker);
                }
                if arrow_head_visible(config, is_connected, nothing_selected) {
                    arrows.push(ArrowJob {
                        from: arrow_from,
                        tip: tgt_screen,
                        color: colors.end.gamma_multiply(strength as f32 / 255.0),
                        length: geometry::arrow_length(zoom, config.min_size_pct, config.scale_arrow_heads),
                        priority: geometry::arrow_priority(
                            selected_edge,
                            false,
                            selected_edge && !selection.symbols().is_empty(),
                        ),
                    });
                }
                continue;
            }
            let color = base_color.gamma_multiply(alpha as f32 / 255.0);
            let width = geometry::edge_width_px(selected_edge, backwards, zoom);
            let stroke = Stroke::new(width, color);

            // The path of the edge on screen.
            let k = config.bezier_curvature;
            let path: Vec<Pos2> = match config.style {
                EdgeStyle::Bezier => {
                    let ctrl = bezier_points(src_screen, src_dir, tgt_screen, tgt_dir, k, zoom);
                    (0..=CURVE_SAMPLES)
                        .map(|i| cubic(ctrl, i as f32 / CURVE_SAMPLES as f32))
                        .collect()
                }
                EdgeStyle::Step => geometry::step_points(src_screen, tgt_screen),
                EdgeStyle::Line => vec![src_screen, tgt_screen],
                EdgeStyle::Pcb => geometry::pcb_points(src_screen, tgt_screen),
            };
            // Gradient gap: only plain edges at least Min Dist long (world px).
            let gap_visible = (config.use_gradient && override_color.is_none() && !selected_edge)
                .then(|| {
                    geometry::gradient_visible_fraction(
                        config.gradient_gap_mode,
                        config.gradient_gap_pct,
                        config.gradient_fixed_visible_px,
                        config.gradient_min_dist,
                        geometry::polyline_length(&path) / zoom,
                    )
                })
                .flatten();
            let arrow_len =
                geometry::arrow_length(zoom, config.min_size_pct, config.scale_arrow_heads);

            {
                match gap_visible {
                    Some(visible) => {
                        draw_gap_gradient(painter, &path, width, base_color, alpha, visible)
                    }
                    None if config.style == EdgeStyle::Bezier => {
                        // The solid curve is one bezier shape, flattened by egui.
                        let ctrl = bezier_points(src_screen, src_dir, tgt_screen, tgt_dir, k, zoom);
                        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                            ctrl,
                            false,
                            Color32::TRANSPARENT,
                            stroke,
                        ));
                    }
                    None => draw_path(painter, &path, stroke),
                }

                if config.show_connection_markers {
                    // `#9ABAF2` at alpha .5, a line tall.
                    let marker = style::MARKER_COLOR.gamma_multiply(0.5);
                    let line_h = crate::nodes::file_node::line_height(font_size);
                    let radius = |proxy: bool| geometry::marker_radius(line_h, proxy, zoom);
                    painter.circle_filled(src_screen, radius(src_proxy.is_some()), marker);
                    painter.circle_filled(tgt_screen, radius(tgt_proxy.is_some()), marker);
                }

                // No arrow on backwards edges, nor when the gap leaves no
                // stroke at the tips. Arrows share a 16 px grid: the highest
                // priority wins a cell (decided after the loop).
                let hidden = world_backwards || gap_visible.is_some_and(|v| v <= 0.0);
                if arrow_head_visible(config, is_connected, nothing_selected) && !hidden {
                    arrows.push(ArrowJob {
                        from: path[path.len().saturating_sub(2)],
                        tip: tgt_screen,
                        color,
                        length: arrow_len,
                        priority: geometry::arrow_priority(
                            selected_edge,
                            backwards,
                            selected_edge && !selection.symbols().is_empty(),
                        ),
                    });
                }
            }
        }
    }
    let tips: Vec<(Pos2, u8)> = arrows.iter().map(|a| (a.tip, a.priority)).collect();
    for index in geometry::arrows_to_draw(&tips) {
        let a = &arrows[index];
        draw_arrow_head(painter, a.from, a.tip, a.color, a.length);
    }
}

/// Paints one wire of a semantic level and returns the point the arrow head
/// points from. A direct wire is one cubic with a color that runs along it; a
/// bridge is its two ends; a cycle is the loop of [`wires::cycle_path`].
#[allow(clippy::too_many_arguments)]
fn paint_wire(
    painter: &egui::Painter,
    kind: WireKind,
    curve: [Pos2; 4],
    src: Pos2,
    tgt: Pos2,
    colors: WireColors,
    strength: u8,
    width: f32,
) -> Pos2 {
    use egui::epaint::{CubicBezierShape, PathStroke};

    let fade = strength as f32 / 255.0;
    // A color that runs along the wire from left to right; a solid one when
    // both ends are the same.
    let stroke = |colors: WireColors| {
        if colors.start == colors.end {
            PathStroke::new(width, colors.start.gamma_multiply(fade))
        } else {
            PathStroke::new_uv(width, move |rect: Rect, at: Pos2| {
                colors.at((at.x - rect.left()) / rect.width().max(1.0)).gamma_multiply(fade)
            })
        }
    };
    match kind {
        WireKind::Direct => {
            painter.add(CubicBezierShape::from_points_stroke(curve, false, Color32::TRANSPARENT, stroke(colors)));
            cubic(curve, 0.97)
        }
        WireKind::Bridge => {
            let [first, last] = wires::bridge_stubs(curve);
            let solid = |color: Color32| PathStroke::new(width, color.gamma_multiply(fade));
            painter.add(CubicBezierShape::from_points_stroke(first, false, Color32::TRANSPARENT, solid(colors.start)));
            painter.add(CubicBezierShape::from_points_stroke(last, false, Color32::TRANSPARENT, solid(colors.end)));
            cubic(last, 0.9)
        }
        WireKind::Cycle => {
            let path = wires::cycle_path(src, tgt);
            let from = path[path.len().saturating_sub(2)];
            painter.add(egui::Shape::line(path, stroke(colors)));
            from
        }
    }
}

/// An arrow head waiting for the collision pass.
struct ArrowJob {
    from: Pos2,
    tip: Pos2,
    color: Color32,
    length: f32,
    priority: u8,
}

/// Touch the side of the actual name facing the other endpoint, not the file
/// border or a replacement label. The arrow tip stays outside the glyphs.
fn glyph_anchor(rect: Rect, outward: f32) -> Pos2 {
    if outward > 0.0 {
        rect.right_center()
    } else {
        rect.left_center()
    }
}

/// Where an edge meets `node`: on `side`, at the first line of `span` when
/// the node draws it (where its port sits), else at the top. Returns the
/// point and the outward direction of that side (+1 right, -1 left).
fn anchor(
    node: &FileNode,
    rect: Rect,
    span: Option<LineSpan>,
    side: PortSide,
    font_size: f32,
) -> (Pos2, f32) {
    let dir = match side {
        PortSide::Right => 1.0,
        PortSide::Left => -1.0,
    };
    let x = if dir > 0.0 { rect.right() } else { rect.left() };
    let y = span
        .and_then(|s| node.line_anchor_y(s.start, font_size))
        .unwrap_or(rect.top() + HEADER_HEIGHT * 0.5);
    (Pos2::new(x, y), dir)
}

/// LSP "Dim Dependency Edges": an edge not linked to the active symbol
/// keeps `1 - dim` of its alpha.
pub(crate) fn symbol_dimmed(alpha: u8, connected: bool, dim: Option<f32>) -> u8 {
    match dim.filter(|_| !connected) {
        Some(dim) => (alpha as f32 * (1.0 - dim.clamp(0.0, 1.0))).round() as u8,
        None => alpha,
    }
}

/// Middle of `side` of a collapsed folder's box.
fn box_anchor(rect: Rect, side: PortSide) -> (Pos2, f32) {
    match side {
        PortSide::Right => (rect.right_center(), 1.0),
        PortSide::Left => (rect.left_center(), -1.0),
    }
}

/// Arrow heads follow v2's "Arrow Heads › Only selected": with `only_selected`
/// on they mark only the edges of the current selection.
fn arrow_head_visible(
    config: &EdgeStyleConfig,
    is_connected: bool,
    nothing_selected: bool,
) -> bool {
    config.show_arrow_heads && (!config.only_selected || (is_connected && !nothing_selected))
}

fn rgb(c: [f32; 3]) -> Color32 {
    Color32::from_rgb(
        (c[0] * 255.0) as u8,
        (c[1] * 255.0) as u8,
        (c[2] * 255.0) as u8,
    )
}

/// Channels of `color` scaled by `percent` (100 keeps it).
fn lightness(color: Color32, percent: f32) -> Color32 {
    let f = (percent / 100.0).clamp(0.0, 2.0);
    let c = |v: u8| ((v as f32 * f).round()).clamp(0.0, 255.0) as u8;
    Color32::from_rgb(c(color.r()), c(color.g()), c(color.b()))
}

fn draw_path(painter: &egui::Painter, path: &[Pos2], stroke: Stroke) {
    painter.add(egui::Shape::line(path.to_vec(), stroke));
}

/// Gradient gap: the stroke is full at both tips and fades to nothing toward
/// the middle, leaving the `visible` share of each end drawn (see
/// [`geometry::gradient_alpha`]).
fn draw_gap_gradient(
    painter: &egui::Painter,
    path: &[Pos2],
    width: f32,
    base: Color32,
    alpha: u8,
    visible: f32,
) {
    for (a, b, t) in geometry::polyline_pieces(path, CURVE_SAMPLES) {
        let f = geometry::gradient_alpha(t, visible);
        if f <= 0.0 {
            continue;
        }
        let c = Color32::from_rgba_unmultiplied(
            base.r(),
            base.g(),
            base.b(),
            (alpha as f32 * f).round() as u8,
        );
        painter.line_segment([a, b], Stroke::new(width, c));
    }
}

fn draw_arrow_head(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, arrow_size: f32) {
    let dir = Vec2::new(to.x - from.x, to.y - from.y);
    let len = dir.length();
    if len < 1.0 {
        return;
    }
    let dir = dir / len;
    let perp = Vec2::new(-dir.y, dir.x);

    let tip = to;
    let half = geometry::arrow_half_width(arrow_size);
    let left = tip - dir * arrow_size + perp * half;
    let right = tip - dir * arrow_size - perp * half;

    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(content: &str, x: f32) -> FileNode {
        FileNode::new(1, "a.rs".into(), content.to_string(), egui::pos2(x, 0.0))
    }

    #[test]
    fn anchor_sits_on_the_given_side_at_the_span_line() {
        let node = file("a\nb\nc\n", 0.0);
        let rect = node.world_rect(100.0, 10.0);
        let span = Some(LineSpan { start: 2, end: 2 });
        let line_y = node.line_anchor_y(2, 10.0).unwrap();

        assert_eq!(
            anchor(&node, rect, span, PortSide::Right, 10.0),
            (Pos2::new(100.0, line_y), 1.0)
        );
        assert_eq!(
            anchor(&node, rect, span, PortSide::Left, 10.0),
            (Pos2::new(0.0, line_y), -1.0)
        );
    }

    #[test]
    fn anchor_falls_back_to_the_header() {
        let header_y = HEADER_HEIGHT * 0.5;
        let mut node = file("a\nb\n", 0.0);
        let rect = node.world_rect(100.0, 10.0);
        assert_eq!(
            anchor(&node, rect, None, PortSide::Right, 10.0).0.y,
            header_y,
            "no span"
        );
        let past_end = Some(LineSpan { start: 7, end: 7 });
        assert_eq!(
            anchor(&node, rect, past_end, PortSide::Right, 10.0).0.y,
            header_y,
            "line not drawn"
        );
        // A collapsed long file showing no lines: every line attaches to the
        // marker row, the first row of the code area.
        node.collapsed = true;
        node.shown_lines = 0;
        let first = Some(LineSpan { start: 0, end: 0 });
        assert_eq!(
            anchor(&node, rect, first, PortSide::Right, 10.0).0.y,
            node.line_anchor_y(0, 10.0).unwrap(),
            "the marker row"
        );
    }

    fn config(only_selected: bool, opacity_mode: OpacityMode) -> EdgeStyleConfig {
        EdgeStyleConfig {
            only_selected,
            opacity_mode,
            ..Default::default()
        }
    }

    #[test]
    fn lightness_scales_the_channels() {
        let c = Color32::from_rgb(100, 120, 160);
        assert_eq!(lightness(c, 100.0), c);
        assert_eq!(lightness(c, 50.0), Color32::from_rgb(50, 60, 80));
        assert_eq!(lightness(c, 200.0), Color32::from_rgb(200, 240, 255));
    }

    #[test]
    fn arrow_heads_only_on_the_selection_when_only_selected() {
        let mut cfg = config(true, OpacityMode::Depth);
        cfg.show_arrow_heads = true;
        assert!(!arrow_head_visible(&cfg, false, true), "nothing selected");
        assert!(!arrow_head_visible(&cfg, false, false), "unconnected");
        assert!(arrow_head_visible(&cfg, true, false), "selection edge");
        cfg.only_selected = false;
        assert!(arrow_head_visible(&cfg, false, true), "all edges");
        cfg.show_arrow_heads = false;
        assert!(!arrow_head_visible(&cfg, true, false), "arrows off");
    }

    #[test]
    fn glyph_anchor_touches_the_name_not_the_file_border() {
        let name = Rect::from_min_max(Pos2::new(60.0, 80.0), Pos2::new(110.0, 92.0));
        assert_eq!(glyph_anchor(name, -1.0), Pos2::new(60.0, 86.0));
        assert_eq!(glyph_anchor(name, 1.0), Pos2::new(110.0, 86.0));
    }

    #[test]
    fn symbol_dim_fades_only_edges_off_the_active_symbol() {
        assert_eq!(symbol_dimmed(200, false, Some(0.8)), 40);
        assert_eq!(symbol_dimmed(200, true, Some(0.8)), 200);
        assert_eq!(symbol_dimmed(200, false, None), 200);
        assert_eq!(symbol_dimmed(200, false, Some(1.5)), 0, "clamped");
    }
}
