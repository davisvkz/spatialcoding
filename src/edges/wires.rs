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
//! The stroke is 2 px on the screen whatever the zoom. The functions here
//! only compute shapes and colors; the renderer paints them.

use egui::{Color32, Pos2, Rect, Vec2};

use crate::canvas::scope_palette::oklch;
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
/// Stroke width in screen pixels, and when there are very many wires.
pub const STROKE_PX: f32 = 2.0;
pub const DENSE_STROKE_PX: f32 = 1.5;
pub const DENSE_WIRES: usize = 1000;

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
/// and in from the left, with rounded corners.
pub fn cycle_path(src: Pos2, tgt: Pos2) -> Vec<Pos2> {
    let out = src.x + LOOP_OUT_PX;
    let back = tgt.x - LOOP_OUT_PX;
    // The level to cross at: between the ends when they are apart, else
    // below both.
    let level = if (src.y - tgt.y).abs() >= LOOP_DROP_PX {
        (src.y + tgt.y) * 0.5
    } else {
        src.y.max(tgt.y) + LOOP_DROP_PX
    };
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

    /// A cycle ends a little bluer.
    pub fn cycle() -> Self {
        let t = crate::ui::tokens::tokens();
        Self { start: t.wire_start, end: t.wire_cycle_end }
    }

    /// A wire that is not part of what is selected: grey, and half seen.
    pub fn lowlight() -> Self {
        Self { start: oklch(0.46, 0.012, 262.0), end: oklch(0.52, 0.012, 262.0) }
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
        let path = cycle_path(p(400.0, 300.0), p(100.0, 280.0));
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
        let path = cycle_path(p(400.0, 100.0), p(100.0, 500.0));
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
        assert_eq!(hex(WireColors::cycle().end), "#6b76f6");
        let grey = WireColors::lowlight();
        assert!(grey.start.r().abs_diff(grey.start.b()) < 30, "grey, not blue");
    }
}
