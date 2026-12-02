//! The wires of the semantic levels.
//!
//! At Architecture, Package, Module and Code a wire is one of three kinds, as
//! in the Etchpad's map:
//!
//! - **direct**: a cubic curve from the right side of the source to the left
//!   side of the target, with handles of a fixed length in screen pixels;
//! - **bridge**: a wire that is long, or would cross a third node; only its
//!   two ends are drawn, a stub of each, so it does not cut the map in two;
//! - **cycle**: a wire that goes back (the target is to the left of the
//!   source) or sits on a cycle of constructs: it leaves to the right, goes
//!   round and comes into the target from the left.
//!
//! The stroke is 2 px on the screen whatever the zoom, and thicker for a wire
//! that stands for several: the edges that join the same two ends are one
//! wire with a count. Wires that share an end are spread along it so they do
//! not lie on each other. The functions here only compute shapes and colors;
//! the renderer paints them.

use egui::{Color32, Pos2, Rect, Vec2};

use crate::edges::geometry::cubic;

/// Length of the handles of a direct wire, in screen pixels.
pub const HANDLE_PX: f32 = 64.0;
/// How far a cycle leaves the source to the right (and enters the target on the left).
pub const LOOP_OUT_PX: f32 = 32.0;
/// How far a cycle goes below or above the two ends when they are level.
pub const LOOP_DROP_PX: f32 = 64.0;
/// Roundness of the corners of a cycle.
const CORNER_PX: f32 = 16.0;
/// The share of a bridge wire that is drawn at each end.
pub const STUB_FRACTION: f32 = 0.2375;
/// Samples of a curve when looking for the nodes it crosses.
const CROSSING_SAMPLES: usize = 24;
/// A wire longer than this many times the canvas width is a bridge.
pub const LONG_WIRE_WIDTHS: f32 = 1.5;
/// Stroke width in screen pixels, and when there are very many wires: the
/// design's `--wire-shaft-width`, kept in the tokens.
pub const STROKE_PX: f32 = crate::ui::tokens::WIRE_WIDTH;
pub const DENSE_STROKE_PX: f32 = crate::ui::tokens::WIRE_WIDTH_DENSE;
pub const DENSE_WIRES: usize = 1000;
/// The widest a wire gets, however many edges it stands for.
pub const MAX_STROKE_PX: f32 = 5.0;
/// Distance between the wires that share an end of a card.
pub const FAN_PX: f32 = 6.0;
/// How near the pointer has to be to a wire to be on it.
pub const HIT_PX: f32 = 6.0;
/// The arrow head: its arms go back 5 px and out 4 px from the tip.
pub const ARROW_BACK_PX: f32 = 5.0;
pub const ARROW_OUT_PX: f32 = 4.0;
/// Distance between the flow marks of a wire being read.
pub const FLOW_SPACING_PX: f32 = 30.0;
/// A flow mark: the length of each arm and its angle from the wire.
pub const FLOW_ARM_PX: f32 = 10.0;
pub const FLOW_ANGLE_DEG: f32 = 40.0;
/// The hidden middle of a bridge shows as the pointer nears it: this
/// opaque with the pointer on it, nothing from this far away.
pub const BRIDGE_MIDDLE_ALPHA: f32 = 0.29;
pub const BRIDGE_REVEAL_PX: f32 = 60.0;
/// How much further out each next loop from the same end goes.
pub const LANE_PX: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireKind {
    Direct,
    Bridge,
    Cycle,
}

/// The width of a wire on the screen.
pub fn stroke_px(wires: usize) -> f32 {
    if wires > DENSE_WIRES { DENSE_STROKE_PX } else { STROKE_PX }
}

/// The width of a wire that stands for `count` edges: a pixel more each time
/// the count doubles, up to [`MAX_STROKE_PX`].
pub fn weight_px(base: f32, count: usize) -> f32 {
    (base + (count.max(1) as f32).log2()).min(MAX_STROKE_PX.max(base))
}

/// How far to move each wire along the end it shares with the others.
/// `ends` gives, for each wire of one end, where its other end is and how
/// much room there is on each side of the shared point. The wires are spread
/// [`FAN_PX`] apart (closer when the room is short), in the order of their
/// other ends, so they do not cross on the way out.
pub fn fan_offsets(ends: &[(Pos2, f32)]) -> Vec<f32> {
    let count = ends.len();
    if count < 2 {
        return vec![0.0; count];
    }
    let room = ends.iter().map(|end| end.1).fold(f32::INFINITY, f32::min).max(0.0);
    let spacing = FAN_PX.min(room * 2.0 / (count - 1) as f32);
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| ends[a].0.y.total_cmp(&ends[b].0.y).then(ends[a].0.x.total_cmp(&ends[b].0.x)));
    let mut offsets = vec![0.0; count];
    for (slot, &index) in order.iter().enumerate() {
        offsets[index] = (slot as f32 - (count - 1) as f32 * 0.5) * spacing;
    }
    offsets
}

/// The distance from `point` to a curve.
pub fn distance_to_curve(curve: [Pos2; 4], point: Pos2) -> f32 {
    let samples: Vec<Pos2> = (0..=CROSSING_SAMPLES).map(|i| cubic(curve, i as f32 / CROSSING_SAMPLES as f32)).collect();
    distance_to_path(&samples, point)
}

/// The distance from `point` to a polyline.
pub fn distance_to_path(path: &[Pos2], point: Pos2) -> f32 {
    path.windows(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let along = b - a;
            let t = if along.length_sq() < 1e-6 { 0.0 } else { ((point - a).dot(along) / along.length_sq()).clamp(0.0, 1.0) };
            (point - (a + along * t)).length()
        })
        .fold(f32::INFINITY, f32::min)
}

/// The arrow head at `tip` of a wire that comes from `from`: an open chevron,
/// its two arms and the tip between them. `scale` is 1 for a 2 px wire.
pub fn arrow_head(from: Pos2, tip: Pos2, scale: f32) -> Option<[Pos2; 3]> {
    let along = tip - from;
    if along.length() < 0.5 {
        return None;
    }
    let along = along.normalized();
    let across = Vec2::new(-along.y, along.x);
    let back = tip - along * ARROW_BACK_PX * scale;
    Some([back + across * ARROW_OUT_PX * scale, tip, back - across * ARROW_OUT_PX * scale])
}

/// A flow mark at `at` on a wire going `way`: an open chevron whose two arms
/// are [`FLOW_ARM_PX`] long and open [`FLOW_ANGLE_DEG`] from the wire.
pub fn flow_chevron(at: Pos2, way: Vec2) -> Option<[Pos2; 3]> {
    if way.length() < 1e-3 {
        return None;
    }
    let along = way.normalized();
    let across = Vec2::new(-along.y, along.x);
    let (sin, cos) = FLOW_ANGLE_DEG.to_radians().sin_cos();
    let back = at - along * FLOW_ARM_PX * cos;
    Some([back + across * FLOW_ARM_PX * sin, at, back - across * FLOW_ARM_PX * sin])
}

/// How opaque the middle of a bridge is with the pointer `distance` pixels
/// from it: [`BRIDGE_MIDDLE_ALPHA`] on it, fading to nothing at
/// [`BRIDGE_REVEAL_PX`].
pub fn bridge_middle_alpha(distance: f32) -> f32 {
    BRIDGE_MIDDLE_ALPHA * (1.0 - distance / BRIDGE_REVEAL_PX).clamp(0.0, 1.0)
}

/// Where the flow marks of a direct wire go, and which way each points: one
/// every [`FLOW_SPACING_PX`] along the curve, none near the ends.
pub fn flow_marks(curve: [Pos2; 4]) -> Vec<(Pos2, Vec2)> {
    const STEPS: usize = 96;
    let mut marks = Vec::new();
    let mut travelled = 0.0;
    let mut next = FLOW_SPACING_PX;
    let mut previous = curve[0];
    let total: f32 = (1..=STEPS).map(|i| (cubic(curve, i as f32 / STEPS as f32) - cubic(curve, (i - 1) as f32 / STEPS as f32)).length()).sum();
    for i in 1..=STEPS {
        let point = cubic(curve, i as f32 / STEPS as f32);
        let step = point - previous;
        travelled += step.length();
        if travelled >= next && total - travelled > FLOW_SPACING_PX * 0.6 && step.length() > 1e-3 {
            marks.push((point, step.normalized()));
            next += FLOW_SPACING_PX;
        }
        previous = point;
    }
    marks
}

/// Where the straight line from `inside` to `outside` leaves `rect`, for the
/// tag of a wire whose other end is out of view. `None` when both are in.
pub fn exit_point(inside: Pos2, outside: Pos2, rect: Rect) -> Option<Pos2> {
    if rect.contains(outside) || !rect.contains(inside) {
        return None;
    }
    let way = outside - inside;
    let mut t = 1.0_f32;
    if way.x > 0.0 {
        t = t.min((rect.right() - inside.x) / way.x);
    } else if way.x < 0.0 {
        t = t.min((rect.left() - inside.x) / way.x);
    }
    if way.y > 0.0 {
        t = t.min((rect.bottom() - inside.y) / way.y);
    } else if way.y < 0.0 {
        t = t.min((rect.top() - inside.y) / way.y);
    }
    Some(inside + way * t.clamp(0.0, 1.0))
}

/// The curve of a direct wire from `src` (leaving toward `src_dir`, +1 for
/// right) to `tgt` (entering from `tgt_dir`, -1 for left).
pub fn direct_curve(src: Pos2, src_dir: f32, tgt: Pos2, tgt_dir: f32) -> [Pos2; 4] {
    let handle = HANDLE_PX.min((tgt - src).length() * 0.5);
    [src, src + Vec2::new(src_dir * handle, 0.0), tgt + Vec2::new(tgt_dir * handle, 0.0), tgt]
}

/// The part of a cubic between the parameters `from` and `to`, as a cubic.
pub fn split_cubic(curve: [Pos2; 4], from: f32, to: f32) -> [Pos2; 4] {
    let lerp = |a: Pos2, b: Pos2, t: f32| a + (b - a) * t;
    // The curve cut at `t`, keeping the part after (`keep_end`) or before it.
    let cut = |c: [Pos2; 4], t: f32, keep_end: bool| {
        let (ab, bc, cd) = (lerp(c[0], c[1], t), lerp(c[1], c[2], t), lerp(c[2], c[3], t));
        let (abc, bcd) = (lerp(ab, bc, t), lerp(bc, cd, t));
        let point = lerp(abc, bcd, t);
        if keep_end { [point, bcd, cd, c[3]] } else { [c[0], ab, abc, point] }
    };
    let after = cut(curve, from, true);
    if to >= 1.0 {
        return after;
    }
    cut(after, (to - from) / (1.0 - from), false)
}

/// The two ends of a bridge wire: the first and the last [`STUB_FRACTION`].
pub fn bridge_stubs(curve: [Pos2; 4]) -> [[Pos2; 4]; 2] {
    [split_cubic(curve, 0.0, STUB_FRACTION), split_cubic(curve, 1.0 - STUB_FRACTION, 1.0)]
}

/// The path of a cycle from `src` (a right side) to `tgt` (a left side):
/// out [`LOOP_OUT_PX`] to the right, across at a level that clears both ends,
/// and in from the left, with rounded corners. `lane` is how many loops
/// already leave the same end: each next one goes [`LANE_PX`] further out, so
/// the loops of one card run side by side.
pub fn cycle_path(src: Pos2, tgt: Pos2, lane: usize) -> Vec<Pos2> {
    let further = lane as f32 * LANE_PX;
    let out = src.x + LOOP_OUT_PX + further;
    let back = tgt.x - LOOP_OUT_PX - further;
    // The level to cross at: between the ends when they are apart, else
    // below both.
    let level = if (src.y - tgt.y).abs() >= LOOP_DROP_PX {
        (src.y + tgt.y) * 0.5
    } else {
        src.y.max(tgt.y) + LOOP_DROP_PX
    } + further;
    let corners = [src, Pos2::new(out, src.y), Pos2::new(out, level), Pos2::new(back, level), Pos2::new(back, tgt.y), tgt];
    rounded(&corners)
}

/// A polyline with its corners cut by quarter-arcs of at most [`CORNER_PX`].
fn rounded(corners: &[Pos2]) -> Vec<Pos2> {
    let mut out = vec![corners[0]];
    for window in corners.windows(3) {
        let (before, corner, after) = (window[0], window[1], window[2]);
        let (to_before, to_after) = (before - corner, after - corner);
        let radius = CORNER_PX.min(to_before.length() * 0.5).min(to_after.length() * 0.5);
        if radius < 0.5 {
            out.push(corner);
            continue;
        }
        let enter = corner + to_before.normalized() * radius;
        let leave = corner + to_after.normalized() * radius;
        for step in 0..=6 {
            let t = step as f32 / 6.0;
            // A quadratic curve through the corner.
            let a = enter + (corner - enter) * t;
            let b = corner + (leave - corner) * t;
            out.push(a + (b - a) * t);
        }
    }
    out.push(*corners.last().expect("a cycle has corners"));
    out
}

/// Whether `curve` crosses a rectangle of `obstacles` other than the ones the
/// wire starts or ends on. The rectangles are shrunk a little so a wire that
/// only brushes a border is not a crossing.
pub fn crosses_a_node(curve: [Pos2; 4], obstacles: &[Rect]) -> bool {
    let bounds = Rect::from_points(&curve);
    let samples: Vec<Pos2> = (0..=CROSSING_SAMPLES).map(|i| cubic(curve, i as f32 / CROSSING_SAMPLES as f32)).collect();
    let (start, end) = (curve[0], curve[3]);
    obstacles
        .iter()
        .filter(|rect| rect.intersects(bounds))
        .filter(|rect| !rect.expand(2.0).contains(start) && !rect.expand(2.0).contains(end))
        .any(|rect| {
            let inner = rect.shrink(4.0);
            inner.is_positive() && samples.iter().any(|point| inner.contains(*point))
        })
}

/// What kind of wire this is. `cycle` is whether the edge sits on a cycle of
/// constructs or goes back on the layout; `canvas_width` is the width of the
/// canvas on the screen.
pub fn classify(cycle: bool, curve: [Pos2; 4], canvas_width: f32, obstacles: &[Rect]) -> WireKind {
    if cycle {
        return WireKind::Cycle;
    }
    let length = (curve[3] - curve[0]).length();
    if length > LONG_WIRE_WIDTHS * canvas_width || crosses_a_node(curve, obstacles) {
        WireKind::Bridge
    } else {
        WireKind::Direct
    }
}

/// The colors of a wire: where it starts and where it ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireColors {
    pub start: Color32,
    pub end: Color32,
}

impl WireColors {
    /// A wire at rest: blue to purple.
    pub fn normal() -> Self {
        let t = crate::ui::tokens::tokens();
        Self { start: t.wire_start, end: t.wire_end }
    }

    /// A cycle runs from blue to red, the color of an edge that goes back.
    pub fn cycle() -> Self {
        let t = crate::ui::tokens::tokens();
        Self { start: t.wire_start, end: t.wire_cycle_end }
    }

    /// A wire that is not part of what is selected: grey, and half seen.
    pub fn lowlight() -> Self {
        let t = crate::ui::tokens::tokens();
        Self { start: t.wire_dim, end: t.wire_dim_end }
    }

    /// The path being traced: gold from end to end.
    pub fn trace() -> Self {
        let t = crate::ui::tokens::tokens();
        Self { start: t.trace_gold, end: t.trace_gold }
    }

    /// The color a fraction `t` (0..1) of the way along the wire.
    pub fn at(self, t: f32) -> Color32 {
        self.start.lerp_to_gamma(self.end, t.clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Pos2 {
        Pos2::new(x, y)
    }

    fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::from_min_max(p(x0, y0), p(x1, y1))
    }

    #[test]
    fn a_direct_wire_leaves_to_the_right_and_enters_from_the_left_with_fixed_handles() {
        let curve = direct_curve(p(100.0, 50.0), 1.0, p(500.0, 200.0), -1.0);
        assert_eq!((curve[0], curve[3]), (p(100.0, 50.0), p(500.0, 200.0)));
        assert_eq!(curve[1], p(164.0, 50.0), "64 px out, level with the source");
        assert_eq!(curve[2], p(436.0, 200.0), "64 px before the target");
        // The same handles however far apart the ends are.
        let far = direct_curve(p(0.0, 0.0), 1.0, p(5000.0, 10.0), -1.0);
        assert_eq!(far[1].x, 64.0);
        // Close ends shorten them rather than overshoot.
        let near = direct_curve(p(0.0, 0.0), 1.0, p(40.0, 0.0), -1.0);
        assert_eq!(near[1].x, 20.0);
    }

    #[test]
    fn a_curve_cut_in_two_stubs_covers_the_two_ends() {
        let curve = direct_curve(p(0.0, 0.0), 1.0, p(1000.0, 300.0), -1.0);
        let [first, last] = bridge_stubs(curve);
        assert_eq!(first[0], curve[0]);
        assert_eq!(last[3], curve[3]);
        let first_end = cubic(curve, STUB_FRACTION);
        assert!((first[3] - first_end).length() < 1e-3);
        let last_start = cubic(curve, 1.0 - STUB_FRACTION);
        assert!((last[0] - last_start).length() < 1e-3);
        // A point inside a stub lies on the curve.
        let inside = cubic(first, 0.5);
        let on_curve = cubic(curve, STUB_FRACTION * 0.5);
        assert!((inside - on_curve).length() < 1e-3);
        // Almost none of the middle is drawn: the two ends are under half of the wire.
        let drawn = (cubic(curve, STUB_FRACTION) - curve[0]).length() + (curve[3] - cubic(curve, 1.0 - STUB_FRACTION)).length();
        assert!(drawn < 0.5 * (curve[3] - curve[0]).length(), "{drawn}");
    }

    #[test]
    fn a_cycle_leaves_to_the_right_goes_round_and_enters_from_the_left() {
        // The target is to the left of the source, a little above.
        let path = cycle_path(p(400.0, 300.0), p(100.0, 280.0), 0);
        assert_eq!(path.first(), Some(&p(400.0, 300.0)));
        assert_eq!(path.last(), Some(&p(100.0, 280.0)));
        assert!(path.iter().any(|point| point.x >= 400.0 + LOOP_OUT_PX - 1.0), "goes out to the right of the source");
        assert!(path.iter().any(|point| point.x <= 100.0 - LOOP_OUT_PX + 1.0), "comes in from the left of the target");
        let lowest = path.iter().map(|point| point.y).fold(f32::MIN, f32::max);
        assert!((lowest - (300.0 + LOOP_DROP_PX)).abs() < 1.0, "level ends loop below both: {lowest}");
        // The way in is horizontal, from the left.
        let [before, last] = [path[path.len() - 2], path[path.len() - 1]];
        assert!(last.x > before.x && (last.y - before.y).abs() < 6.0, "{before:?} -> {last:?}");
        // No corner is sharp: every step is short.
        assert!(path.windows(2).all(|w| (w[1] - w[0]).length() < 400.0));
    }

    #[test]
    fn a_cycle_between_ends_that_are_far_apart_crosses_between_them() {
        let path = cycle_path(p(400.0, 100.0), p(100.0, 500.0), 0);
        let crossing = path.iter().filter(|point| (point.y - 300.0).abs() < 1.0).count();
        assert!(crossing >= 2, "goes across at the middle level");
    }

    #[test]
    fn a_wire_that_crosses_a_third_node_or_is_very_long_is_a_bridge() {
        let curve = direct_curve(p(100.0, 100.0), 1.0, p(900.0, 100.0), -1.0);
        let wide = 1000.0;
        assert_eq!(classify(false, curve, wide, &[]), WireKind::Direct);
        // A node in the way.
        let in_the_way = r(450.0, 60.0, 550.0, 140.0);
        assert_eq!(classify(false, curve, wide, &[in_the_way]), WireKind::Bridge);
        // The nodes the wire starts and ends on do not count.
        let source = r(0.0, 60.0, 100.0, 140.0);
        let target = r(900.0, 60.0, 1000.0, 140.0);
        assert_eq!(classify(false, curve, wide, &[source, target]), WireKind::Direct);
        // A node off to the side does not count.
        assert_eq!(classify(false, curve, wide, &[r(450.0, 400.0, 550.0, 500.0)]), WireKind::Direct);
        // Longer than a canvas and a half.
        let long = direct_curve(p(0.0, 0.0), 1.0, p(2000.0, 0.0), -1.0);
        assert_eq!(classify(false, long, wide, &[]), WireKind::Bridge);
        // A cycle is a cycle, however long.
        assert_eq!(classify(true, long, wide, &[in_the_way]), WireKind::Cycle);
    }

    #[test]
    fn the_stroke_is_two_pixels_and_one_and_a_half_when_there_are_very_many_wires() {
        assert_eq!(stroke_px(10), 2.0);
        assert_eq!(stroke_px(DENSE_WIRES), 2.0);
        assert_eq!(stroke_px(DENSE_WIRES + 1), 1.5);
    }

    #[test]
    fn the_colors_run_from_blue_to_purple() {
        let normal = WireColors::normal();
        let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        assert_eq!(hex(normal.start), "#3b82f6");
        assert_eq!(hex(normal.end), "#9a65e6");
        assert_eq!(normal.at(0.0), normal.start);
        assert_eq!(normal.at(1.0), normal.end);
        assert_eq!(normal.at(7.0), normal.end, "kept in range");
        // A cycle ends red, not in a purple a shade off the direct wire's.
        let cycle = WireColors::cycle().end;
        assert!(cycle.r() > 0xd0 && cycle.g() < 0x80 && cycle.b() < 0x80, "{}", hex(cycle));
        let grey = WireColors::lowlight();
        assert!(grey.start.r().abs_diff(grey.start.b()) < 30, "grey, not blue");
        assert_eq!(hex(WireColors::trace().start), "#eab308");
    }

    #[test]
    fn a_wire_for_several_edges_is_thicker_up_to_a_limit() {
        assert_eq!(weight_px(2.0, 1), 2.0);
        assert_eq!(weight_px(2.0, 2), 3.0);
        assert_eq!(weight_px(2.0, 4), 4.0);
        assert_eq!(weight_px(2.0, 400), MAX_STROKE_PX);
        assert_eq!(weight_px(1.5, 0), 1.5, "no wire is thinner than one edge");
    }

    #[test]
    fn wires_that_share_an_end_are_spread_in_the_order_of_their_other_ends() {
        // Three wires leave one card; their targets are at 300, 100 and 200.
        let offsets = fan_offsets(&[(p(500.0, 300.0), 40.0), (p(500.0, 100.0), 40.0), (p(500.0, 200.0), 40.0)]);
        assert_eq!(offsets, vec![FAN_PX, -FAN_PX, 0.0]);
        // No two are on the same point, and none cross on the way out.
        assert!(offsets[1] < offsets[2] && offsets[2] < offsets[0]);
        // A short side keeps them all on it.
        let tight = fan_offsets(&[(p(0.0, 0.0), 4.0), (p(0.0, 10.0), 4.0), (p(0.0, 20.0), 4.0), (p(0.0, 30.0), 4.0), (p(0.0, 40.0), 4.0)]);
        assert!(tight.iter().all(|offset| offset.abs() <= 4.0), "{tight:?}");
        assert!(tight.windows(2).all(|pair| pair[1] > pair[0]));
        // No room at all (the end is a word of the code): nothing moves.
        assert_eq!(fan_offsets(&[(p(0.0, 0.0), 0.0), (p(0.0, 10.0), 0.0)]), vec![0.0, 0.0]);
        assert_eq!(fan_offsets(&[(p(0.0, 0.0), 40.0)]), vec![0.0]);
    }

    #[test]
    fn the_pointer_is_on_a_wire_when_it_is_within_a_few_pixels_of_its_curve() {
        let curve = direct_curve(p(0.0, 0.0), 1.0, p(400.0, 0.0), -1.0);
        assert!(distance_to_curve(curve, p(200.0, 3.0)) < HIT_PX);
        assert!(distance_to_curve(curve, p(200.0, 30.0)) > HIT_PX);
        assert!(distance_to_curve(curve, p(-20.0, 0.0)) > HIT_PX, "past the end");
        let path = [p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)];
        assert_eq!(distance_to_path(&path, p(104.0, 50.0)), 4.0);
    }

    #[test]
    fn the_arrow_head_is_a_chevron_that_points_where_the_wire_goes() {
        let [upper, tip, lower] = arrow_head(p(0.0, 0.0), p(100.0, 0.0), 1.0).unwrap();
        assert_eq!(tip, p(100.0, 0.0));
        assert_eq!((upper.x, lower.x), (95.0, 95.0));
        assert_eq!((upper.y - lower.y).abs(), 2.0 * ARROW_OUT_PX);
        assert!(arrow_head(p(5.0, 5.0), p(5.0, 5.0), 1.0).is_none(), "no direction, no head");
    }

    #[test]
    fn a_flow_chevron_has_ten_pixel_arms_at_forty_degrees() {
        let [upper, tip, lower] = flow_chevron(p(50.0, 20.0), Vec2::new(3.0, 0.0)).unwrap();
        assert_eq!(tip, p(50.0, 20.0));
        for arm in [upper, lower] {
            assert!(((arm - tip).length() - FLOW_ARM_PX).abs() < 1e-3);
            let angle = ((tip.x - arm.x) / FLOW_ARM_PX).acos().to_degrees();
            assert!((angle - FLOW_ANGLE_DEG).abs() < 1e-2, "{angle}");
        }
        assert!(upper.y > tip.y && lower.y < tip.y && upper.x == lower.x, "one arm on each side, behind the tip");
        // It points where the wire goes, whatever that is.
        let [_, tip, _] = flow_chevron(p(0.0, 0.0), Vec2::new(0.0, -1.0)).unwrap();
        let [upper, _, lower] = flow_chevron(p(0.0, 0.0), Vec2::new(0.0, -1.0)).unwrap();
        assert!(upper.y > tip.y && lower.y > tip.y, "behind a tip that points up");
        assert!(flow_chevron(p(0.0, 0.0), Vec2::ZERO).is_none());
    }

    #[test]
    fn the_middle_of_a_bridge_fades_in_as_the_pointer_nears_it() {
        assert_eq!(bridge_middle_alpha(0.0), BRIDGE_MIDDLE_ALPHA);
        assert_eq!(bridge_middle_alpha(BRIDGE_REVEAL_PX), 0.0);
        assert_eq!(bridge_middle_alpha(500.0), 0.0);
        assert!((bridge_middle_alpha(30.0) - BRIDGE_MIDDLE_ALPHA * 0.5).abs() < 1e-4);
        assert!(bridge_middle_alpha(10.0) > bridge_middle_alpha(40.0));
    }

    #[test]
    fn the_wire_widths_are_the_design_tokens() {
        assert_eq!((STROKE_PX, DENSE_STROKE_PX), (crate::ui::tokens::WIRE_WIDTH, crate::ui::tokens::WIRE_WIDTH_DENSE));
        assert_eq!(stroke_px(10), 2.0);
        assert_eq!(stroke_px(DENSE_WIRES + 1), 1.5);
    }

    #[test]
    fn flow_marks_follow_the_wire_and_keep_clear_of_its_ends() {
        let curve = direct_curve(p(0.0, 0.0), 1.0, p(300.0, 0.0), -1.0);
        let marks = flow_marks(curve);
        assert!(marks.len() >= 6, "{}", marks.len());
        assert!(marks.iter().all(|(at, way)| at.x > 20.0 && at.x < 285.0 && way.x > 0.9));
        assert!(flow_marks(direct_curve(p(0.0, 0.0), 1.0, p(30.0, 0.0), -1.0)).is_empty(), "too short for a mark");
    }

    #[test]
    fn a_wire_to_something_out_of_view_leaves_the_canvas_at_a_point_of_its_border() {
        let canvas = r(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(exit_point(p(500.0, 300.0), p(1500.0, 300.0), canvas), Some(p(1000.0, 300.0)));
        assert_eq!(exit_point(p(500.0, 300.0), p(500.0, -300.0), canvas), Some(p(500.0, 0.0)));
        let corner = exit_point(p(500.0, 300.0), p(2500.0, 1300.0), canvas).unwrap();
        assert!((corner.y - 550.0).abs() < 1.0 && corner.x == 1000.0, "{corner:?}");
        assert_eq!(exit_point(p(500.0, 300.0), p(600.0, 300.0), canvas), None, "both in view");
        assert_eq!(exit_point(p(-5.0, 300.0), p(1500.0, 300.0), canvas), None, "it does not start in view");
    }

    #[test]
    fn loops_from_the_same_end_run_side_by_side() {
        let first = cycle_path(p(400.0, 300.0), p(100.0, 280.0), 0);
        let second = cycle_path(p(400.0, 300.0), p(100.0, 280.0), 1);
        let rightmost = |path: &[Pos2]| path.iter().map(|point| point.x).fold(f32::MIN, f32::max);
        let lowest = |path: &[Pos2]| path.iter().map(|point| point.y).fold(f32::MIN, f32::max);
        assert_eq!(rightmost(&second) - rightmost(&first), LANE_PX);
        assert_eq!(lowest(&second) - lowest(&first), LANE_PX);
    }
}
