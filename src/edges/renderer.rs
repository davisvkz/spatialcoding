use egui::{Color32, Pos2, Rect, Stroke, Vec2};
use std::collections::{HashMap, HashSet};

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
    /// The card or file the pointer is on: its wires are lit.
    pub focus: Option<WireFocus>,
    /// Where the pointer is on the canvas, to find the wire under it.
    pub pointer: Option<Pos2>,
    /// The ends of the links of the trail being traced, as (user, used):
    /// drawn in gold over everything.
    pub trace: Vec<(WireFocus, WireFocus)>,
    /// The ends of the links the trace lights in the wires' own colors: the
    /// traced construct and what it meets.
    pub lit: Vec<(WireFocus, WireFocus)>,
    /// The trace tray is open: every wire that is neither on the trail nor
    /// lit by it is quiet, whatever is selected or under the pointer.
    pub tracing: bool,
}

/// What is known of a wire when it is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WireMarks {
    /// On the trail being traced.
    pub traced: bool,
    /// Lit by the trace: between the traced construct and what it meets.
    pub lit: bool,
    /// Part of the selection (or a highlighted change).
    pub connected: bool,
    /// Touches the card under the pointer.
    pub focused: bool,
    /// The pointer is on the wire itself.
    pub pointed: bool,
    /// Something is selected and this is not part of it.
    pub lowlight: bool,
    /// It has a color of its own (a change, a barrel, a re-export).
    pub own_color: bool,
    /// It closes a cycle.
    pub cycle: bool,
}

/// The colors a wire is painted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireTone {
    /// Gold: the trail.
    Trace,
    /// Its own color.
    Own,
    /// Grey: not part of what is being read.
    Lowlight,
    /// Blue to red.
    Cycle,
    /// Blue to purple.
    Normal,
}

/// How a wire is painted: its colors and how strong it is, out of 255. With
/// the trace tray open there is one rule: the trail is gold, what the trace
/// lights and the wire under the pointer are whole, and every other wire is
/// grey and half seen, selected or not.
pub fn wire_tone(marks: WireMarks, tracing: bool) -> (WireTone, u8) {
    let own = |marks: WireMarks| {
        if marks.own_color {
            WireTone::Own
        } else if marks.cycle {
            WireTone::Cycle
        } else {
            WireTone::Normal
        }
    };
    if marks.traced {
        return (WireTone::Trace, 255);
    }
    if tracing {
        return if marks.lit || marks.pointed { (own(marks), 255) } else { (WireTone::Lowlight, LOWLIGHT_STRENGTH) };
    }
    let lit = marks.connected || marks.focused || marks.pointed;
    match (lit, marks.lowlight) {
        (true, _) => (own(marks), 255),
        (false, true) if marks.own_color => (WireTone::Own, LOWLIGHT_STRENGTH),
        (false, true) => (WireTone::Lowlight, LOWLIGHT_STRENGTH),
        (false, false) => (own(marks), IDLE_STRENGTH),
    }
}

/// A file, or the lines of one of its cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WireFocus {
    pub node: u64,
    /// First and last line of the card; `None` for the whole file.
    pub lines: Option<(usize, usize)>,
}

impl WireFocus {
    /// Whether an edge end at `span` of `node` is inside it.
    pub fn holds(&self, node: u64, span: Option<LineSpan>) -> bool {
        self.node == node
            && match (self.lines, span) {
                (None, _) => true,
                (Some((first, last)), Some(span)) => (first..=last).contains(&span.start),
                (Some(_), None) => false,
            }
    }
}

/// The wire under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireHover {
    pub source_node: u64,
    pub target_node: u64,
    /// How many edges the wire stands for.
    pub count: usize,
}

/// A wire of a semantic level before it is painted: the edges that join the
/// same two points are one of these, with a count.
struct WireJob {
    src: Pos2,
    tgt: Pos2,
    src_dir: f32,
    tgt_dir: f32,
    /// Room on each side of the end to spread the wires that share it.
    src_room: f32,
    tgt_room: f32,
    /// Part of the selection (or a highlighted change).
    connected: bool,
    /// Something is selected and this is not part of it.
    lowlight: bool,
    /// Touches the card under the pointer.
    focused: bool,
    /// On the trail being traced.
    traced: bool,
    /// Lit by the trace.
    lit: bool,
    cycle: bool,
    override_color: Option<Color32>,
    count: usize,
    source_node: u64,
    target_node: u64,
    /// Where the name of the definition is, for the labels.
    name: Option<NameSpan>,
}

/// How strong a wire is when nothing asks for it: the web is quiet until a
/// card is pointed at or selected.
const IDLE_STRENGTH: u8 = 170;
/// A wire off the selection.
const LOWLIGHT_STRENGTH: u8 = 128;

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

/// An edge that this frame draws, on one layer or the other, and what its
/// filters worked out on the way. The web is drawn below the nodes and the
/// selection's edges above them, each in two passes, so every edge used to go
/// through the same filters four times a frame: they are passed once, by
/// [`candidates`], and the two calls of [`draw_edges`] read what is left.
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    edge: u64,
    is_connected: bool,
    changes_highlight: bool,
    /// The source is to the right of the target, in the world.
    world_backwards: bool,
    /// The collapsed folder each end is drawn on, when it is.
    src_proxy: Option<(u64, Rect)>,
    tgt_proxy: Option<(u64, Rect)>,
    src_rect: Rect,
    tgt_rect: Rect,
    /// The two rects together, in the world: both ends of the edge are on
    /// them, wherever exactly.
    reach: Rect,
}

/// How far out of the rect of its node or folder an end of an edge is taken
/// to be at most, in screen px, when an edge is dropped before its ends are
/// worked out.
const END_SLACK_PX: f32 = 16.0;

/// The edges a frame draws: shown by the style, between two files that are
/// there and that no isolation leaves out, not inside one collapsed folder,
/// and in a scope the settings include. In the order of the store.
pub fn candidates(
    edges: &EdgeStore,
    nodes: &NodeStore,
    config: &EdgeStyleConfig,
    selection: &Selection,
    (node_width, font_size): (f32, f32),
    visibility: &EdgeVisibility,
) -> Vec<Candidate> {
    profiling::function_scope!();
    let mut out = Vec::with_capacity(edges.len());
    for edge in edges.all_edges() {
        if !edge.is_visible(config) || visibility.shares_proxy(edge.source_node, edge.target_node) {
            continue;
        }
        let (Some(src), Some(tgt)) = (nodes.get_file(edge.source_node), nodes.get_file(edge.target_node)) else {
            continue;
        };
        // An isolation hides files where they are: their edges go with them.
        if nodes.is_isolated_out(edge.source_node) || nodes.is_isolated_out(edge.target_node) {
            continue;
        }
        let is_connected = edge.is_selected(selection);
        let src_rect = visibility.endpoint_rect(src, node_width, font_size);
        let tgt_rect = visibility.endpoint_rect(tgt, node_width, font_size);
        let world_backwards = geometry::is_backwards(src_rect, tgt_rect);
        if !visibility.includes(edge, config, is_connected, world_backwards, (&src.path, &tgt.path)) {
            continue;
        }
        out.push(Candidate {
            edge: edge.id,
            is_connected,
            changes_highlight: config.highlight_changes && edge.change.is_changed(),
            world_backwards,
            src_proxy: visibility.proxy(edge.source_node),
            tgt_proxy: visibility.proxy(edge.target_node),
            src_rect,
            tgt_rect,
            reach: src_rect.union(tgt_rect),
        });
    }
    out
}

pub fn draw_edges(
    painter: &egui::Painter,
    candidates: &[Candidate],
    edges: &EdgeStore,
    nodes: &NodeStore,
    viewport: &Viewport,
    config: &EdgeStyleConfig,
    selection: &Selection,
    font_size: f32,
    symbol_rect: &mut dyn FnMut(&FileNode, NameSpan) -> Option<Rect>,
    projected_rect: &mut dyn FnMut(&FileNode, Option<LineSpan>) -> Option<Rect>,
    collapse: &CollapseRouting,
    layer: EdgeLayer,
) -> Option<WireHover> {
    let clip = painter.clip_rect();
    let zoom = viewport.zoom;
    let mut arrows: Vec<ArrowJob> = Vec::new();
    let mut jobs: Vec<WireJob> = Vec::new();
    // What the edges are made of, handed to the painter in one go: each
    // shape handed over alone takes the context's lock.
    let mut shapes: Vec<egui::Shape> = Vec::with_capacity(candidates.len());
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
        for candidate in candidates {
            let Candidate { is_connected, changes_highlight, world_backwards, src_proxy, tgt_proxy, src_rect, tgt_rect, .. } = *candidate;
            if (is_connected || changes_highlight) != connected_pass {
                continue;
            }
            let selected_edge = (emphasize_selection && is_connected) || changes_highlight;
            let backwards = config.highlight_reverse_layout && world_backwards;
            if (selected_edge || backwards || collapse.over_cards) != (layer == EdgeLayer::Above) {
                continue;
            }
            // Both ends are on the two rects: an edge whose rects are out of
            // view, or too close for it to be as long as the shortest edge
            // drawn, is dropped here, before its ends are worked out. Zoomed
            // out that is most of them.
            let reach = viewport.world_to_screen_rect(candidate.reach).expand(END_SLACK_PX);
            if !clip.intersects(reach) || reach.size().length() < min_len_px {
                continue;
            }
            let Some(edge) = edges.get(candidate.edge) else { continue };
            let (Some(src), Some(tgt)) = (nodes.get_file(edge.source_node), nodes.get_file(edge.target_node)) else {
                continue;
            };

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

            // The room at each end to spread the wires that share it: half
            // the side of the card or of the folder, none on a word of code.
            let side_room = |rect: Rect| (rect.height() * 0.5 - 3.0).max(0.0);
            let (mut src_room, mut tgt_room) = (0.0, 0.0);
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
                        .map(|rect| {
                            src_room = side_room(rect);
                            projection(rect, SOURCE_SIDE)
                        })
                })
                .unwrap_or_else(|| {
                    if src_proxy.is_some() {
                        src_room = side_room(viewport.world_to_screen_rect(src_rect));
                    }
                    viewport.world_to_screen(src_point)
                });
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
                        .map(|rect| {
                            tgt_room = side_room(rect);
                            projection(rect, TARGET_SIDE)
                        })
                })
                .unwrap_or_else(|| {
                    if tgt_proxy.is_some() {
                        tgt_room = side_room(viewport.world_to_screen_rect(tgt_rect));
                    }
                    viewport.world_to_screen(tgt_point)
                });
            let edge_rect = egui::Rect::from_two_pos(src_screen, tgt_screen);
            if !clip.intersects(edge_rect) {
                continue;
            }

            if (tgt_screen - src_screen).length() < min_len_px {
                continue;
            }

            let mut factor = if selected_edge { 1.0 } else { geometry::depth_opacity(config.opacity_mode, src.folders_apart(tgt)) };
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
                // The semantic levels: the edge joins the wire between its two
                // points, painted after the loop (see `paint_wires`).
                let ends = |focus: &WireFocus| {
                    focus.holds(edge.source_node, edge.source_span) || focus.holds(edge.target_node, edge.target_span)
                };
                // The edge runs from the user to the used, as the pairs do.
                let joins = |pairs: &[(WireFocus, WireFocus)]| {
                    pairs.iter().any(|(from, to)| from.holds(edge.source_node, edge.source_span) && to.holds(edge.target_node, edge.target_span))
                };
                jobs.push(WireJob {
                    src: src_screen,
                    tgt: tgt_screen,
                    src_dir,
                    tgt_dir,
                    src_room,
                    tgt_room,
                    connected: connected_pass,
                    lowlight: !nothing_selected && emphasize_selection && !is_connected,
                    focused: context.focus.as_ref().is_some_and(ends),
                    traced: joins(&context.trace),
                    lit: joins(&context.lit),
                    cycle: world_backwards || context.cycles.contains(&edge.id),
                    override_color,
                    count: 1,
                    source_node: edge.source_node,
                    target_node: edge.target_node,
                    name: edge.name_span,
                });
                continue;
            }
            let color = base_color.gamma_multiply(alpha as f32 / 255.0);
            let width = geometry::edge_width_px(selected_edge, backwards, zoom);
            let stroke = Stroke::new(width, color);

            // The path of the edge on screen.
            let k = config.bezier_curvature;
            // Gradient gap: only plain edges at least Min Dist long (world px).
            let wants_gap = config.use_gradient && override_color.is_none() && !selected_edge;
            let curve = (config.style == EdgeStyle::Bezier).then(|| bezier_points(src_screen, src_dir, tgt_screen, tgt_dir, k, zoom));
            // A curve with no gradient is one shape that egui flattens: its
            // points are only worked out here when the gradient cuts it.
            let path: Vec<Pos2> = match (config.style, curve) {
                (EdgeStyle::Bezier, Some(ctrl)) if wants_gap => (0..=CURVE_SAMPLES).map(|i| cubic(ctrl, i as f32 / CURVE_SAMPLES as f32)).collect(),
                (EdgeStyle::Bezier, _) => Vec::new(),
                (EdgeStyle::Step, _) => geometry::step_points(src_screen, tgt_screen),
                (EdgeStyle::Line, _) => vec![src_screen, tgt_screen],
                (EdgeStyle::Pcb, _) => geometry::pcb_points(src_screen, tgt_screen),
            };
            // The point the arrow head points from: the last but one of the
            // path's points.
            let before_tip = match curve {
                Some(ctrl) => cubic(ctrl, (CURVE_SAMPLES - 1) as f32 / CURVE_SAMPLES as f32),
                None => path[path.len().saturating_sub(2)],
            };
            let gap_visible = wants_gap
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
                        gap_gradient(&mut shapes, &path, width, base_color, alpha, visible)
                    }
                    None if let Some(ctrl) = curve => {
                        // The solid curve is one bezier shape, flattened by egui.
                        shapes.push(egui::epaint::CubicBezierShape::from_points_stroke(ctrl, false, Color32::TRANSPARENT, stroke).into());
                    }
                    None => shapes.push(egui::Shape::line(path.clone(), stroke)),
                }

                if config.show_connection_markers {
                    // `#9ABAF2` at alpha .5, a line tall.
                    let marker = style::MARKER_COLOR.gamma_multiply(0.5);
                    let line_h = crate::nodes::file_node::line_height(font_size);
                    let radius = |proxy: bool| geometry::marker_radius(line_h, proxy, zoom);
                    shapes.push(egui::Shape::circle_filled(src_screen, radius(src_proxy.is_some()), marker));
                    shapes.push(egui::Shape::circle_filled(tgt_screen, radius(tgt_proxy.is_some()), marker));
                }

                // No arrow on backwards edges, nor when the gap leaves no
                // stroke at the tips. Arrows share a 16 px grid: the highest
                // priority wins a cell (decided after the loop).
                let hidden = world_backwards || gap_visible.is_some_and(|v| v <= 0.0);
                if arrow_head_visible(config, is_connected, nothing_selected) && !hidden {
                    arrows.push(ArrowJob {
                        from: before_tip,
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
    painter.extend(shapes);
    let tips: Vec<(Pos2, u8)> = arrows.iter().map(|a| (a.tip, a.priority)).collect();
    for index in geometry::arrows_to_draw(&tips) {
        let a = &arrows[index];
        draw_arrow_head(painter, a.from, a.tip, a.color, a.length);
    }
    collapse.wires.as_ref().and_then(|context| paint_wires(painter, jobs, context, nodes, collapse.symbol_dim))
}

/// The edges that join the same two points become one wire with a count.
fn merge_wires(jobs: Vec<WireJob>) -> Vec<WireJob> {
    type Point = (i32, i32);
    let key = |point: Pos2| -> Point { (point.x.round() as i32, point.y.round() as i32) };
    let mut wires: Vec<WireJob> = Vec::new();
    let mut at: HashMap<(Point, Point), usize> = HashMap::new();
    for job in jobs {
        match at.entry((key(job.src), key(job.tgt))) {
            std::collections::hash_map::Entry::Occupied(found) => {
                let wire = &mut wires[*found.get()];
                wire.count += 1;
                wire.connected |= job.connected;
                wire.focused |= job.focused;
                wire.traced |= job.traced;
                wire.lit |= job.lit;
                wire.cycle |= job.cycle;
                wire.lowlight &= job.lowlight;
                wire.override_color = wire.override_color.or(job.override_color);
            }
            std::collections::hash_map::Entry::Vacant(free) => {
                free.insert(wires.len());
                wires.push(job);
            }
        }
    }
    wires
}

/// Spreads the wires that share an end along the side they share.
fn fan_out(wires: &mut [WireJob]) {
    let key = |point: Pos2| (point.x.round() as i32, point.y.round() as i32);
    for at_source in [true, false] {
        let mut groups: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for (index, wire) in wires.iter().enumerate() {
            groups.entry(key(if at_source { wire.src } else { wire.tgt })).or_default().push(index);
        }
        for group in groups.values().filter(|group| group.len() > 1) {
            let ends: Vec<(Pos2, f32)> = group
                .iter()
                .map(|&index| {
                    let wire = &wires[index];
                    if at_source { (wire.tgt, wire.src_room) } else { (wire.src, wire.tgt_room) }
                })
                .collect();
            for (&index, offset) in group.iter().zip(wires::fan_offsets(&ends)) {
                if at_source {
                    wires[index].src.y += offset;
                } else {
                    wires[index].tgt.y += offset;
                }
            }
        }
    }
}

/// The name a wire's end is called by in a label: the word of the definition
/// when the edge names one, with its file.
fn end_name(nodes: &NodeStore, node: u64, name: Option<NameSpan>) -> String {
    let Some(file) = nodes.get_file(node) else { return String::new() };
    let word = name.and_then(|span| file.content.lines().nth(span.line)?.get(span.start_byte..span.end_byte));
    match word {
        Some(word) => format!("{}  ·  {word}", file.file_name()),
        None => file.file_name().to_owned(),
    }
}

/// A small label on the canvas: the destination of a bridge, the file a wire
/// leaves the view for, what the wire under the pointer joins.
fn paint_pill(painter: &egui::Painter, at: Pos2, align: egui::Align2, text: &str) {
    let tokens = crate::ui::tokens::tokens();
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(10.5), tokens.fg2);
    let size = galley.size() + egui::vec2(12.0, 6.0);
    let mut rect = align.anchor_size(at, size);
    // Kept inside the canvas.
    let clip = painter.clip_rect().shrink(4.0);
    if clip.width() > size.x && clip.height() > size.y {
        rect = rect.translate(egui::vec2(
            (clip.left() - rect.left()).max(0.0) - (rect.right() - clip.right()).max(0.0),
            (clip.top() - rect.top()).max(0.0) - (rect.bottom() - clip.bottom()).max(0.0),
        ));
    }
    painter.rect(rect, 6.0, tokens.bg3, Stroke::new(1.0_f32, tokens.border1), egui::StrokeKind::Inside);
    painter.galley(rect.min + egui::vec2(6.0, 3.0), galley, tokens.fg2);
}

/// Paints the wires of a semantic level: merged by their ends, spread where
/// they share one, the quiet ones first and the ones being read on top.
/// Returns the wire under the pointer.
fn paint_wires(
    painter: &egui::Painter,
    jobs: Vec<WireJob>,
    context: &WireContext,
    nodes: &NodeStore,
    symbol_dim: Option<f32>,
) -> Option<WireHover> {
    let clip = painter.clip_rect();
    let mut wires = merge_wires(jobs);
    fan_out(&mut wires);
    let shape = |wire: &WireJob| {
        let curve = wires::direct_curve(wire.src, wire.src_dir, wire.tgt, wire.tgt_dir);
        (curve, wires::classify(wire.cycle, curve, clip.width(), &context.obstacles))
    };
    // The loops that leave the same end run side by side.
    let mut lanes: HashMap<(i32, i32), usize> = HashMap::new();
    let lane_of: Vec<usize> = wires
        .iter()
        .map(|wire| {
            if shape(wire).1 != WireKind::Cycle {
                return 0;
            }
            let lane = lanes.entry((wire.src.x.round() as i32, (wire.src.y / 24.0).round() as i32)).or_default();
            *lane += 1;
            *lane - 1
        })
        .collect();
    // The wire under the pointer: the nearest within reach. A bridge is
    // only where it is drawn, at its two ends.
    let hovered = context.pointer.filter(|at| clip.contains(*at)).and_then(|at| {
        wires
            .iter()
            .enumerate()
            .map(|(index, wire)| {
                let (curve, kind) = shape(wire);
                let distance = match kind {
                    WireKind::Direct => wires::distance_to_curve(curve, at),
                    WireKind::Bridge => wires::bridge_stubs(curve)
                        .iter()
                        .map(|stub| wires::distance_to_curve(*stub, at))
                        .fold(f32::INFINITY, f32::min),
                    WireKind::Cycle => wires::distance_to_path(&wires::cycle_path(wire.src, wire.tgt, lane_of[index]), at),
                };
                (index, distance)
            })
            .filter(|(_, distance)| *distance <= wires::HIT_PX)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    });
    // The quiet web first, then what is being read, then the traced path.
    let marks_of = |index: usize| {
        let wire = &wires[index];
        WireMarks {
            traced: wire.traced,
            lit: wire.lit,
            connected: wire.connected,
            focused: wire.focused,
            pointed: hovered == Some(index),
            lowlight: wire.lowlight,
            own_color: wire.override_color.is_some(),
            cycle: false,
        }
    };
    let rank = |index: usize| {
        let marks = marks_of(index);
        let read = if context.tracing { marks.lit } else { marks.connected || marks.focused };
        (marks.traced, marks.pointed, read)
    };
    let mut order: Vec<usize> = (0..wires.len()).collect();
    order.sort_by_key(|&index| rank(index));
    let base = wires::stroke_px(context.wire_count);
    for index in order {
        let wire = &wires[index];
        let pointed = hovered == Some(index);
        let (curve, kind) = shape(wire);
        let (tone, strength) = wire_tone(WireMarks { cycle: kind == WireKind::Cycle, ..marks_of(index) }, context.tracing);
        // A wire that is read whole has the marks of its way.
        let lit = strength == 255;
        let colors = match (tone, wire.override_color) {
            (WireTone::Trace, _) => WireColors::trace(),
            (WireTone::Own, Some(color)) => WireColors { start: color, end: color },
            (WireTone::Lowlight, _) => WireColors::lowlight(),
            (WireTone::Cycle, _) => WireColors::cycle(),
            (WireTone::Normal | WireTone::Own, _) => WireColors::normal(),
        };
        // What the trace reads stays whole when a symbol dims the rest.
        let kept = wire.traced || if context.tracing { wire.lit } else { wire.connected };
        let strength = symbol_dimmed(strength, kept, symbol_dim);
        if strength < 2 {
            continue;
        }
        let fade = strength as f32 / 255.0;
        let width = wires::weight_px(base, wire.count) + if pointed { 1.0 } else { 0.0 };
        let arrow_from = paint_wire(painter, kind, curve, wire.src, wire.tgt, colors, strength, width, lane_of[index]);
        // Every wire ends in an open arrow head.
        let head_color = colors.end.gamma_multiply(fade);
        if let Some(head) = wires::arrow_head(arrow_from, wire.tgt, (width / wires::STROKE_PX).max(1.0)) {
            painter.add(egui::Shape::line(head.to_vec(), Stroke::new(width.min(3.0), head_color)));
        }
        // The hidden middle of a bridge shows, dashed, as the pointer nears
        // it, and whole while the pointer is on one of its ends.
        if kind == WireKind::Bridge {
            let middle = wires::split_cubic(curve, wires::STUB_FRACTION, 1.0 - wires::STUB_FRACTION);
            let alpha = if pointed {
                wires::BRIDGE_MIDDLE_ALPHA
            } else {
                context
                    .pointer
                    .filter(|at| clip.contains(*at))
                    .map_or(0.0, |at| wires::bridge_middle_alpha(wires::distance_to_curve(middle, at)))
            };
            if alpha > 0.01 {
                let points: Vec<Pos2> = (0..=CURVE_SAMPLES).map(|i| cubic(middle, i as f32 / CURVE_SAMPLES as f32)).collect();
                let stroke = Stroke::new(wires::DENSE_STROKE_PX, colors.at(0.5).gamma_multiply(alpha));
                painter.extend(egui::Shape::dashed_line(&points, stroke, 6.0, 5.0));
            }
        }
        if !lit {
            continue;
        }
        match kind {
            WireKind::Direct => {
                // Marks along the wire show which way it goes.
                for (at, way) in wires::flow_marks(curve) {
                    let Some(mark) = wires::flow_chevron(at, way) else { continue };
                    let t = ((at.x - wire.src.x) / (wire.tgt.x - wire.src.x).abs().max(1.0)).abs();
                    painter.add(egui::Shape::line(mark.to_vec(), Stroke::new(wires::DENSE_STROKE_PX, colors.at(t).gamma_multiply(0.9))));
                }
            }
            WireKind::Bridge => {
                // Where each end goes, since the wire does not show it.
                let [first, last] = wires::bridge_stubs(curve);
                if clip.contains(first[3]) {
                    paint_pill(painter, first[3] + egui::vec2(6.0, 0.0), egui::Align2::LEFT_CENTER, &format!("→ {}", end_name(nodes, wire.target_node, wire.name)));
                }
                if clip.contains(last[0]) && !clip.contains(first[3]) {
                    paint_pill(painter, last[0] - egui::vec2(6.0, 0.0), egui::Align2::RIGHT_CENTER, &format!("{} →", end_name(nodes, wire.source_node, None)));
                }
            }
            WireKind::Cycle => {}
        }
        // An end out of view is named at the border the wire leaves by.
        if kind != WireKind::Bridge {
            if let Some(at) = wires::exit_point(wire.src, wire.tgt, clip) {
                paint_pill(painter, at, egui::Align2::CENTER_CENTER, &format!("→ {}", end_name(nodes, wire.target_node, wire.name)));
            } else if let Some(at) = wires::exit_point(wire.tgt, wire.src, clip) {
                paint_pill(painter, at, egui::Align2::CENTER_CENTER, &format!("{} →", end_name(nodes, wire.source_node, None)));
            }
        }
    }
    let wire = &wires[hovered?];
    if let Some(at) = context.pointer {
        let uses = if wire.count == 1 { "1 use".to_owned() } else { format!("{} uses", wire.count) };
        let text = format!(
            "{}  →  {}  ·  {uses}",
            end_name(nodes, wire.source_node, None),
            end_name(nodes, wire.target_node, wire.name)
        );
        paint_pill(painter, at + egui::vec2(12.0, -14.0), egui::Align2::LEFT_BOTTOM, &text);
    }
    Some(WireHover { source_node: wire.source_node, target_node: wire.target_node, count: wire.count })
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
    lane: usize,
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
            let path = wires::cycle_path(src, tgt, lane);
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

/// Gradient gap: the stroke is full at both tips and fades to nothing toward
/// the middle, leaving the `visible` share of each end drawn (see
/// [`geometry::gradient_alpha`]).
fn gap_gradient(
    shapes: &mut Vec<egui::Shape>,
    path: &[Pos2],
    width: f32,
    base: Color32,
    alpha: u8,
    visible: f32,
) {
    for (a, b, t) in geometry::polyline_pieces_where(path, CURVE_SAMPLES, |t| geometry::gradient_alpha(t, visible) > 0.0) {
        let f = geometry::gradient_alpha(t, visible);
        let c = Color32::from_rgba_unmultiplied(
            base.r(),
            base.g(),
            base.b(),
            (alpha as f32 * f).round() as u8,
        );
        shapes.push(egui::Shape::line_segment([a, b], Stroke::new(width, c)));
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

    #[test]
    fn with_the_trace_open_one_rule_says_which_wires_are_lit() {
        let marks = |traced, lit, pointed| WireMarks { traced, lit, pointed, ..WireMarks::default() };
        assert_eq!(wire_tone(marks(true, false, false), true), (WireTone::Trace, 255), "the trail is gold");
        assert_eq!(wire_tone(marks(true, true, false), true), (WireTone::Trace, 255), "and gold comes before lit");
        assert_eq!(wire_tone(marks(false, true, false), true), (WireTone::Normal, 255), "what the trace meets keeps the wires' colors");
        assert_eq!(wire_tone(marks(false, false, true), true), (WireTone::Normal, 255), "the wire under the pointer is still read");
        // Everything else is quiet, whatever is selected, hovered or colored.
        for bits in 0..16 {
            let other = WireMarks { connected: bits & 1 != 0, focused: bits & 2 != 0, lowlight: bits & 4 != 0, own_color: bits & 8 != 0, ..WireMarks::default() };
            assert_eq!(wire_tone(other, true), (WireTone::Lowlight, LOWLIGHT_STRENGTH), "{other:?}");
        }
        assert_eq!(wire_tone(WireMarks { lit: true, cycle: true, ..WireMarks::default() }, true), (WireTone::Cycle, 255));
        assert_eq!(wire_tone(WireMarks { lit: true, own_color: true, ..WireMarks::default() }, true), (WireTone::Own, 255));
    }

    #[test]
    fn with_the_trace_closed_the_selection_and_the_pointer_light_the_wires() {
        let idle = WireMarks::default();
        assert_eq!(wire_tone(idle, false), (WireTone::Normal, IDLE_STRENGTH));
        assert_eq!(wire_tone(WireMarks { connected: true, ..idle }, false), (WireTone::Normal, 255));
        assert_eq!(wire_tone(WireMarks { focused: true, lowlight: true, ..idle }, false), (WireTone::Normal, 255));
        assert_eq!(wire_tone(WireMarks { lowlight: true, ..idle }, false), (WireTone::Lowlight, LOWLIGHT_STRENGTH));
        assert_eq!(wire_tone(WireMarks { lowlight: true, own_color: true, ..idle }, false), (WireTone::Own, LOWLIGHT_STRENGTH));
        assert_eq!(wire_tone(WireMarks { cycle: true, ..idle }, false), (WireTone::Cycle, IDLE_STRENGTH));
        // Lit by a trace means nothing once the tray is closed.
        assert_eq!(wire_tone(WireMarks { lit: true, lowlight: true, ..idle }, false), (WireTone::Lowlight, LOWLIGHT_STRENGTH));
    }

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
