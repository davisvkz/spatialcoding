//! Pure edge geometry and weights of the Code Canvas v2 reference
//! (`codecanvas/renderizacao/dependency-edges.md`): curve control points,
//! the gradient gap, arrow size, line widths and the folder-distance opacity.

use egui::{Pos2, Rect};
use std::path::Path;

use crate::edges::style::{GradientGapMode, OpacityMode};

/// Longest bezier handle for an edge that runs backwards, in world px.
pub const BEZIER_MAX_BACKWARDS_REACH: f32 = 3000.0;

/// Cubic bezier leaving `from` and entering `to` horizontally. The handles
/// are `h = dx * k` long (`k` 0–2); a backwards edge (`dx < 0`) caps them at
/// 3000 world px (`zoom` converts that to screen px). `*_dir` is +1 when the
/// edge leaves/enters through a right side and -1 through a left side.
pub fn bezier_points(
    from: Pos2,
    from_dir: f32,
    to: Pos2,
    to_dir: f32,
    k: f32,
    zoom: f32,
) -> [Pos2; 4] {
    let dx = to.x - from.x;
    let mut reach = dx.abs() * k.clamp(0.0, 2.0);
    if dx < 0.0 {
        reach = reach.min(BEZIER_MAX_BACKWARDS_REACH * zoom);
    }
    [
        from,
        Pos2::new(from.x + reach * from_dir, from.y),
        Pos2::new(to.x + reach * to_dir, to.y),
        to,
    ]
}

/// Point of the cubic `p` at `t`.
pub fn cubic(p: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    Pos2::new(
        b0 * p[0].x + b1 * p[1].x + b2 * p[2].x + b3 * p[3].x,
        b0 * p[0].y + b1 * p[1].y + b2 * p[2].y + b3 * p[3].y,
    )
}

/// `from → (mid, from.y) → (mid, to.y) → to`, `mid` halfway in x.
pub fn step_points(from: Pos2, to: Pos2) -> Vec<Pos2> {
    let mid_x = (from.x + to.x) * 0.5;
    vec![from, Pos2::new(mid_x, from.y), Pos2::new(mid_x, to.y), to]
}

/// Horizontal, then a 45° diagonal, then horizontal. `Nc = (dx - |dy|) / 2`
/// is each horizontal run; with `|dy| < 1` the edge is a straight line and
/// with `Nc < 0` (no room for the diagonal) it falls back to a step.
pub fn pcb_points(from: Pos2, to: Pos2) -> Vec<Pos2> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if dy.abs() < 1.0 {
        return vec![from, to];
    }
    let run = (dx - dy.abs()) / 2.0;
    if run < 0.0 {
        return step_points(from, to);
    }
    vec![
        from,
        Pos2::new(from.x + run, from.y),
        Pos2::new(from.x + run + dy.abs(), to.y),
        to,
    ]
}

/// Total length of a polyline.
pub fn polyline_length(points: &[Pos2]) -> f32 {
    points.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

/// The polyline cut into about `pieces` equal-length straight pieces:
/// `(start, end, t at the middle of the piece)`.
///
/// The cuts are met in order along the polyline, so it is walked once: a
/// wire of 64 points cut into 64 pieces is drawn for every edge on every
/// frame, and finding each cut from the start again was most of the time of
/// drawing the edges zoomed out.
pub fn polyline_pieces(points: &[Pos2], pieces: usize) -> Vec<(Pos2, Pos2, f32)> {
    polyline_pieces_where(points, pieces, |_| true)
}

/// The pieces of [`polyline_pieces`] whose middle `t` passes `keep`: a
/// gradient with a gap draws only the pieces near the two ends, and the ones
/// of the gap are not worked out.
pub fn polyline_pieces_where(points: &[Pos2], pieces: usize, keep: impl Fn(f32) -> bool) -> Vec<(Pos2, Pos2, f32)> {
    let lengths: Vec<f32> = points.windows(2).map(|w| (w[1] - w[0]).length()).collect();
    let total: f32 = lengths.iter().sum();
    if total <= 0.0 || pieces == 0 {
        return Vec::new();
    }
    // The segment the last cut was on and the length of the ones before it.
    let (mut segment, mut before) = (0usize, 0.0f32);
    let mut at = |distance: f32| -> Pos2 {
        while segment < lengths.len() {
            let len = lengths[segment];
            let left = distance - before;
            if left <= len || len == 0.0 {
                let f = if len == 0.0 { 0.0 } else { left / len };
                return points[segment] + (points[segment + 1] - points[segment]) * f;
            }
            before += len;
            segment += 1;
        }
        *points.last().unwrap()
    };
    // Where the last piece worked out ended, and which piece it was.
    let mut last: Option<(usize, Pos2)> = None;
    (0..pieces)
        .filter_map(|i| {
            let (a, b) = (i as f32 / pieces as f32, (i + 1) as f32 / pieces as f32);
            let t = (a + b) * 0.5;
            if !keep(t) {
                return None;
            }
            let start = match last {
                Some((before, end)) if before + 1 == i => end,
                _ => at(a * total),
            };
            let end = at(b * total);
            last = Some((i, end));
            Some((start, end, t))
        })
        .collect()
}

/// Share of the edge visible at each end when the gradient gap is on.
///
/// `%` mode erases `0.5 ± p/200` of the length (80 % leaves 10 % at each
/// end); Fixed keeps `fixed_px` world px per end. `None` when the edge is
/// shorter than Min Dist (no gradient: it draws solid).
pub fn gradient_visible_fraction(
    mode: GradientGapMode,
    gap_pct: f32,
    fixed_px: f32,
    min_dist: f32,
    length_world: f32,
) -> Option<f32> {
    if length_world <= 0.0 || length_world < min_dist {
        return None;
    }
    let visible = match mode {
        GradientGapMode::Percent => (1.0 - gap_pct.clamp(0.0, 1.0)) * 0.5,
        GradientGapMode::Fixed => (fixed_px.max(0.0) / length_world).min(0.5),
    };
    Some(visible)
}

/// Fade steps per end ("≤ 20 passos").
pub const GRADIENT_STEPS: f32 = 20.0;

/// Alpha factor of the point at `t` (0 at the source, 1 at the target) of
/// an edge with `visible` share at each end: 1 at the tips, fading to 0 at
/// the gap, in at most [`GRADIENT_STEPS`] steps.
pub fn gradient_alpha(t: f32, visible: f32) -> f32 {
    if visible <= 0.0 {
        return 0.0;
    }
    let d = t.min(1.0 - t).max(0.0);
    if d >= visible {
        return 0.0;
    }
    let f = (d / visible * GRADIENT_STEPS).floor() / GRADIENT_STEPS;
    1.0 - f
}

/// Arrow length in screen px. The reference scales the head by
/// `(1/zoom)^(1 + ln p / ln 1000)` in world space, i.e. `10 * zoom^(-ln p /
/// ln 1000)` on screen (p = Min Size, 0.3–1): 10 px at 100 %, shrinking
/// slowly as the view zooms out. Without scaling it stays 10 px.
pub fn arrow_length(zoom: f32, min_size: f32, scale: bool) -> f32 {
    const BASE: f32 = 10.0;
    if !scale {
        return BASE;
    }
    let p = min_size.clamp(0.3, 1.0);
    BASE * zoom.max(1e-4).powf(-p.ln() / 1000f32.ln())
}

/// Half the arrow's base: 5 px for the 10 px head.
pub fn arrow_half_width(length: f32) -> f32 {
    length * 0.5
}

/// Edge widths in world px: 1.5 base, 2.75 selected, 4 backwards, 4.4 selected
/// backwards.
pub fn edge_width_world(selected: bool, backwards: bool) -> f32 {
    match (selected, backwards) {
        (true, true) => 4.4,
        (false, true) => 4.0,
        (true, false) => 2.75,
        (false, false) => 1.5,
    }
}

/// Screen width: the world width scaled by the zoom, never below the 1 px
/// pixel line the reference falls back to when zoomed out.
pub fn edge_width_px(selected: bool, backwards: bool, zoom: f32) -> f32 {
    (edge_width_world(selected, backwards) * zoom).max(1.0)
}

/// Folders between two files: the steps up from one's folder to the closest
/// folder both share, plus the steps down to the other's.
pub fn folder_distance(a: &Path, b: &Path) -> usize {
    // Counted on the paths as they are: this is asked of every edge drawn,
    // on every frame, and used to copy every folder name of both paths.
    fn dirs(path: &Path) -> std::path::Components<'_> {
        path.parent().unwrap_or(Path::new("")).components()
    }
    let common = dirs(a).zip(dirs(b)).take_while(|(x, y)| x == y).count();
    (dirs(a).count() - common) + (dirs(b).count() - common)
}

/// Opacity of an idle edge. Depth: 1 inside one folder, .5 up to two
/// folders apart, .25 up to four, else .125. Full ignores the distance.
pub fn depth_opacity(mode: OpacityMode, distance: usize) -> f32 {
    match mode {
        OpacityMode::Full => 1.0,
        OpacityMode::Depth => match distance {
            0 => 1.0,
            1..=2 => 0.5,
            3..=4 => 0.25,
            _ => 0.125,
        },
    }
}

/// Radius of a connection marker in screen px: `max(0.5, (lineHeight - 2) /
/// 2)` in world px for a code line, 8 for a collapsed folder.
pub fn marker_radius(line_height_world: f32, folder: bool, zoom: f32) -> f32 {
    let world = if folder {
        8.0
    } else {
        ((line_height_world - 2.0) / 2.0).max(0.5)
    };
    world * zoom
}

/// Share of the line width the endpoint rectangle's gradient spans.
pub const ENDPOINT_RECT_SPAN: f32 = 0.75;

/// Side of a collision cell for arrow heads, in screen px.
pub const ARROW_CELL: f32 = 16.0;

/// Priority of an arrow when two share a cell: dependency < backwards <
/// selected < selected backwards < symbol.
pub fn arrow_priority(selected: bool, backwards: bool, symbol: bool) -> u8 {
    if symbol {
        4
    } else {
        match (selected, backwards) {
            (true, true) => 3,
            (true, false) => 2,
            (false, true) => 1,
            (false, false) => 0,
        }
    }
}

/// Which of the arrows `(tip, priority)` are drawn: one per 16 px cell, the
/// highest priority first and the earliest among equals.
pub fn arrows_to_draw(arrows: &[(Pos2, u8)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..arrows.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(arrows[i].1));
    let mut taken = std::collections::HashSet::new();
    let mut drawn: Vec<usize> = order
        .into_iter()
        .filter(|&i| {
            let tip = arrows[i].0;
            taken.insert((
                (tip.x / ARROW_CELL).floor() as i32,
                (tip.y / ARROW_CELL).floor() as i32,
            ))
        })
        .collect();
    drawn.sort_unstable();
    drawn
}

/// An edge from `source` to `target` runs backwards when the importer ends
/// to the right of where the exported file starts:
/// `source.x + source.width > target.x`.
pub fn is_backwards(source: Rect, target: Rect) -> bool {
    source.right() > target.left()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f32, y: f32) -> Pos2 {
        Pos2::new(x, y)
    }

    #[test]
    fn bezier_handles_are_dx_times_k_and_cap_only_when_backwards() {
        let [a, c1, c2, b] = bezier_points(p(0.0, 0.0), 1.0, p(400.0, 100.0), -1.0, 0.5, 1.0);
        assert_eq!((a, b), (p(0.0, 0.0), p(400.0, 100.0)));
        assert_eq!(c1, p(200.0, 0.0));
        assert_eq!(c2, p(200.0, 100.0));
        // A forward edge is never capped…
        let [_, c1, ..] = bezier_points(p(0.0, 0.0), 1.0, p(20_000.0, 0.0), -1.0, 1.0, 1.0);
        assert_eq!(c1.x, 20_000.0);
        // …a backwards one is, at 3000 world px (here zoom .5).
        let [_, c1, ..] = bezier_points(p(20_000.0, 0.0), 1.0, p(0.0, 0.0), -1.0, 1.0, 0.5);
        assert_eq!(c1.x - 20_000.0, 1500.0);
        // k outside 0–2 is clamped.
        let [_, c1, ..] = bezier_points(p(0.0, 0.0), 1.0, p(100.0, 0.0), -1.0, 9.0, 1.0);
        assert_eq!(c1.x, 200.0);
    }

    #[test]
    fn pcb_runs_horizontal_diagonal_horizontal() {
        // dx 100, dy 40: Nc = 30, then 40 diagonal, then 30.
        let pts = pcb_points(p(0.0, 0.0), p(100.0, 40.0));
        assert_eq!(
            pts,
            vec![p(0.0, 0.0), p(30.0, 0.0), p(70.0, 40.0), p(100.0, 40.0)]
        );
        // Upwards mirrors the diagonal.
        let pts = pcb_points(p(0.0, 0.0), p(100.0, -40.0));
        assert_eq!(pts[2], p(70.0, -40.0));
        // |dy| < 1 is a straight line; no room for the diagonal is a step.
        assert_eq!(
            pcb_points(p(0.0, 0.0), p(100.0, 0.5)),
            vec![p(0.0, 0.0), p(100.0, 0.5)]
        );
        assert_eq!(
            pcb_points(p(0.0, 0.0), p(10.0, 100.0)),
            step_points(p(0.0, 0.0), p(10.0, 100.0))
        );
    }

    #[test]
    fn step_turns_at_the_midpoint() {
        assert_eq!(
            step_points(p(0.0, 0.0), p(100.0, 50.0)),
            vec![p(0.0, 0.0), p(50.0, 0.0), p(50.0, 50.0), p(100.0, 50.0)]
        );
    }

    /// The cuts found by walking the polyline once are the ones found by
    /// measuring each from the start, on a bent line with a point repeated.
    #[test]
    fn the_pieces_of_a_polyline_are_where_measuring_each_from_the_start_puts_them() {
        let points: Vec<Pos2> = (0..=64)
            .map(|i| {
                let t = i as f32 / 64.0;
                p(900.0 * t + 40.0 * (t * 9.0).sin(), 300.0 * t * t - 120.0 * (t * 5.0).cos())
            })
            .chain([p(900.0, 300.0), p(900.0, 300.0), p(950.0, 280.0)])
            .collect();
        let total = polyline_length(&points);
        let from_start = |distance: f32| -> Pos2 {
            let mut left = distance;
            for w in points.windows(2) {
                let len = (w[1] - w[0]).length();
                if left <= len || len == 0.0 {
                    let f = if len == 0.0 { 0.0 } else { left / len };
                    return w[0] + (w[1] - w[0]) * f;
                }
                left -= len;
            }
            *points.last().unwrap()
        };
        for pieces in [1usize, 7, 64, 200] {
            let cut = polyline_pieces(&points, pieces);
            assert_eq!(cut.len(), pieces);
            for (i, (start, end, t)) in cut.iter().enumerate() {
                let (a, b) = (i as f32 / pieces as f32, (i + 1) as f32 / pieces as f32);
                assert!((*start - from_start(a * total)).length() < 0.01, "start of piece {i} of {pieces}");
                assert!((*end - from_start(b * total)).length() < 0.01, "end of piece {i} of {pieces}");
                assert_eq!(*t, (a + b) * 0.5);
            }
        }
    }

    #[test]
    fn the_pieces_kept_of_a_polyline_are_the_same_pieces_it_has_among_all() {
        let points: Vec<Pos2> = (0..=64).map(|i| p(i as f32 * 7.0, ((i * i) % 23) as f32 * 3.0)).collect();
        let all = polyline_pieces(&points, 64);
        for visible in [0.0f32, 0.1, 0.25, 0.5, 0.7] {
            let near_the_ends = |t: f32| gradient_alpha(t, visible) > 0.0;
            let kept = polyline_pieces_where(&points, 64, near_the_ends);
            let wanted: Vec<_> = all.iter().copied().filter(|(_, _, t)| near_the_ends(*t)).collect();
            assert_eq!(kept.len(), wanted.len(), "visible {visible}");
            for ((start, end, t), (wanted_start, wanted_end, wanted_t)) in kept.iter().zip(&wanted) {
                assert_eq!(t, wanted_t);
                assert!((*start - *wanted_start).length() < 0.01 && (*end - *wanted_end).length() < 0.01, "visible {visible}, t {t}");
            }
        }
    }

    #[test]
    fn polyline_pieces_cover_the_whole_length_with_midpoint_t() {
        let pieces = polyline_pieces(&[p(0.0, 0.0), p(100.0, 0.0)], 4);
        assert_eq!(pieces.len(), 4);
        assert_eq!(pieces[0], (p(0.0, 0.0), p(25.0, 0.0), 0.125));
        assert_eq!(pieces[3].1, p(100.0, 0.0));
        assert!(polyline_pieces(&[p(1.0, 1.0), p(1.0, 1.0)], 4).is_empty());
    }

    #[test]
    fn percent_gap_leaves_the_complement_visible_at_each_end() {
        let v = |pct| {
            gradient_visible_fraction(GradientGapMode::Percent, pct, 1000.0, 0.0, 5000.0).unwrap()
        };
        assert!((v(0.8) - 0.1).abs() < 1e-6, "80% gap leaves 10% per end");
        assert_eq!(v(0.0), 0.5);
        assert_eq!(v(1.0), 0.0);
    }

    #[test]
    fn fixed_gap_keeps_px_per_end_and_min_dist_disables_it() {
        let f = |len| gradient_visible_fraction(GradientGapMode::Fixed, 0.8, 1000.0, 40_000.0, len);
        assert_eq!(f(39_999.0), None, "shorter than Min Dist draws solid");
        assert_eq!(f(50_000.0), Some(0.02));
        let short = gradient_visible_fraction(GradientGapMode::Fixed, 0.8, 1000.0, 0.0, 1500.0);
        assert_eq!(short, Some(0.5), "never more than half per end");
    }

    #[test]
    fn gradient_alpha_fades_from_the_tips_to_the_gap() {
        assert_eq!(gradient_alpha(0.0, 0.1), 1.0);
        assert_eq!(gradient_alpha(1.0, 0.1), 1.0);
        assert_eq!(gradient_alpha(0.5, 0.1), 0.0, "inside the gap");
        assert_eq!(
            gradient_alpha(0.1, 0.1),
            0.0,
            "gap starts at the visible share"
        );
        let mid = gradient_alpha(0.05, 0.1);
        assert!((mid - 0.5).abs() < 0.06, "{mid}");
        assert!(gradient_alpha(0.02, 0.1) > gradient_alpha(0.08, 0.1));
        assert_eq!(gradient_alpha(0.0, 0.0), 0.0, "no visible share, no stroke");
    }

    #[test]
    fn arrow_length_follows_the_reference_scale_formula() {
        // p = 1: constant 10 px. p = .5 at zoom 1: 10 px.
        assert!((arrow_length(0.01, 1.0, true) - 10.0).abs() < 1e-3);
        assert!((arrow_length(1.0, 0.5, true) - 10.0).abs() < 1e-3);
        // p = .5 at zoom .01: 10 * .01^(0.1003) ≈ 6.3 px.
        assert!((arrow_length(0.01, 0.5, true) - 6.3).abs() < 0.1);
        // Smaller p shrinks faster; scaling off keeps 10 px.
        assert!(arrow_length(0.01, 0.3, true) < arrow_length(0.01, 0.5, true));
        assert_eq!(arrow_length(0.01, 0.5, false), 10.0);
        assert_eq!(arrow_half_width(10.0), 5.0);
    }

    #[test]
    fn widths_follow_selection_and_backwards_with_a_one_pixel_floor() {
        assert_eq!(edge_width_world(false, false), 1.5);
        assert_eq!(edge_width_world(true, false), 2.75);
        assert_eq!(edge_width_world(false, true), 4.0);
        assert_eq!(edge_width_world(true, true), 4.4);
        assert_eq!(edge_width_px(false, false, 1.0), 1.5);
        assert_eq!(edge_width_px(true, true, 0.5), 2.2);
        assert_eq!(edge_width_px(false, false, 0.1), 1.0);
    }

    #[test]
    fn folder_distance_counts_steps_through_the_closest_shared_folder() {
        let d = |a: &str, b: &str| folder_distance(Path::new(a), Path::new(b));
        assert_eq!(d("src/a.rs", "src/b.rs"), 0);
        assert_eq!(d("src/a.rs", "src/x/b.rs"), 1);
        assert_eq!(d("src/x/a.rs", "src/y/b.rs"), 2);
        assert_eq!(d("src/x/y/a.rs", "lib/b.rs"), 3 + 1);
        assert_eq!(d("a.rs", "b.rs"), 0);
    }

    /// The file nodes count how far apart they are from hashes of their
    /// folders, kept when they are made: the same count as from the paths.
    #[test]
    fn two_file_nodes_are_as_many_folders_apart_as_their_paths() {
        let paths = ["a.rs", "b.rs", "src/a.rs", "src/b.rs", "src/x/b.rs", "src/y/b.rs", "src/x/y/a.rs", "lib/b.rs", "/abs/src/a.rs", "/abs/lib/deep/er/b.rs", "/other/a.rs"];
        let node = |path: &str| crate::nodes::file_node::FileNode::new(1, path.into(), String::new(), Pos2::ZERO);
        for a in paths {
            for b in paths {
                assert_eq!(node(a).folders_apart(&node(b)), folder_distance(Path::new(a), Path::new(b)), "{a} and {b}");
            }
        }
    }

    #[test]
    fn depth_opacity_bands_and_full_mode() {
        let depth = |d| depth_opacity(OpacityMode::Depth, d);
        assert_eq!(
            [depth(0), depth(1), depth(2), depth(3), depth(4), depth(5)],
            [1.0, 0.5, 0.5, 0.25, 0.25, 0.125]
        );
        assert_eq!(depth_opacity(OpacityMode::Full, 9), 1.0);
    }

    #[test]
    fn marker_radius_follows_the_line_height_and_the_zoom() {
        assert_eq!(marker_radius(18.0, false, 1.0), 8.0);
        assert_eq!(marker_radius(18.0, false, 0.5), 4.0);
        assert_eq!(
            marker_radius(2.0, false, 1.0),
            0.5,
            "never below half a pixel"
        );
        assert_eq!(
            marker_radius(18.0, true, 0.25),
            2.0,
            "a folder marker has radius 8"
        );
    }

    #[test]
    fn arrows_share_a_cell_by_priority_then_order() {
        let tip = |x: f32, y: f32| Pos2::new(x, y);
        // Two in one cell (the later one outranks), one apart, one tied with the first.
        let arrows = [
            (tip(2.0, 2.0), 0),
            (tip(5.0, 5.0), 2),
            (tip(100.0, 2.0), 0),
            (tip(3.0, 3.0), 2),
        ];
        assert_eq!(
            arrows_to_draw(&arrows),
            vec![1, 2],
            "the selected one wins its cell; the tie keeps the first"
        );
        assert_eq!(arrows_to_draw(&[]), Vec::<usize>::new());
        assert_eq!(
            [
                arrow_priority(false, false, false),
                arrow_priority(false, true, false),
                arrow_priority(true, false, false),
                arrow_priority(true, true, false),
                arrow_priority(true, false, true)
            ],
            [0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn backwards_when_the_importer_ends_right_of_the_exporter_start() {
        let src = Rect::from_min_size(p(0.0, 0.0), egui::vec2(700.0, 100.0));
        let right_of = Rect::from_min_size(p(1200.0, 0.0), egui::vec2(700.0, 100.0));
        let overlapping = Rect::from_min_size(p(600.0, 0.0), egui::vec2(700.0, 100.0));
        assert!(!is_backwards(src, right_of));
        assert!(is_backwards(src, overlapping));
        assert!(is_backwards(right_of, src));
    }
}
