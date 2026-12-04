//! The ribbons between the line of a call site and the card it reaches: a
//! band that leaves the line, crosses to the next column and lands on the
//! card of what is used there, with marks that point the way of the call.
//! The cards record where they and their lines are while they draw (the
//! columns scroll on their own, so only the screen rects of this frame mean
//! anything) and the bands are painted once all of them have.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Id, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2};

use crate::trace::CallSite;
use crate::ui::tokens::{Callout, css_alpha, tokens};

/// How much a ribbon stands out, as the design names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Emphasis {
    /// A call site that is not the one being read.
    Receded,
    /// A call site of a caller or dependency while no row is picked.
    Connection,
    /// The call site that leads from a step of the trail to the next.
    Step,
    /// The current call site of the picked row: the relative focus.
    Selected,
}

impl Emphasis {
    /// The color of the ribbon, opaque.
    pub fn color(self) -> Color32 {
        let t = tokens();
        match self {
            Self::Receded => t.wire_dim,
            Self::Connection => t.wire_start.lerp_to_gamma(t.wire_end, 0.5),
            Self::Step => t.trace_gold,
            Self::Selected => t.relative,
        }
    }

    /// How opaque the band is, out of 255: .10, .30, .50 and .55.
    pub fn alpha(self) -> u8 {
        match self {
            Self::Receded => 26,
            Self::Connection => 77,
            Self::Step => 128,
            Self::Selected => 140,
        }
    }

    /// The fill of the band.
    pub fn fill(self) -> Color32 {
        css_alpha(self.color(), self.alpha())
    }

    /// The wash over the source row of the call site: 16% of the color.
    pub fn wash(self) -> Color32 {
        css_alpha(self.color(), 41)
    }

    /// The edge of that row: 72% of the color.
    pub fn edge(self) -> Color32 {
        css_alpha(self.color(), 184)
    }

    /// The marks that point the way of the call: .9 of the color, .3 when
    /// the ribbon is receded.
    fn cue(self) -> Color32 {
        css_alpha(self.color(), if self == Self::Receded { 77 } else { 230 })
    }
}

/// The column the traced construct and its members are in.
pub const PRIMARY: u32 = u32::MAX;
/// The column of the callers or dependencies.
pub const CONNECTED: u32 = u32::MAX - 1;

/// The call sites of the picked row.
pub const RELATIVE: usize = 1 << 20;
/// The call sites of row `index`, while no row is picked.
pub fn row_group(index: usize) -> usize {
    (1 << 21) + index
}

/// The call sites that make one link, and how their ribbons are drawn:
/// the ones between two steps of the trail, or between the traced construct
/// and a caller or dependency.
#[derive(Debug, Clone)]
pub struct Group<'a> {
    pub id: usize,
    pub sites: &'a [CallSite],
    /// The place being read, when one is.
    pub current: Option<usize>,
    /// The column the lines of the call sites are in (the user's).
    pub source: u32,
    /// The column the ribbons land in (the used one's).
    pub lands: u32,
    /// The emphasis of the current place and of the others.
    pub strong: Emphasis,
    pub rest: Emphasis,
    /// The look of the callout over the name at the current place.
    pub callout: Callout,
    /// Whether these are the places the gutter steps through: a click on
    /// the callout of one reads it.
    pub read: bool,
}

impl Group<'_> {
    pub fn emphasis(&self, place: usize) -> Emphasis {
        if self.current == Some(place) { self.strong } else { self.rest }
    }
}

/// What the cards recorded this frame.
#[derive(Debug, Clone, Default)]
struct Marks {
    /// The line of a call site: its group, which place it is, where it is.
    lines: Vec<(usize, usize, Rect)>,
    /// A card: its column, the key of its construct, where it is.
    cards: Vec<(u32, String, Rect)>,
    /// The card of a column a ribbon lands on when the used construct has
    /// no card of its own there.
    mains: Vec<(u32, Rect)>,
    /// The callout of the current place of a group.
    callouts: Vec<(usize, Rect, Callout)>,
}

const MARKS: &str = "trace-ribbon-marks";

/// Segments of a ribbon; enough for the curve to look smooth.
const STEPS: usize = 24;
/// The marks along a ribbon: how long an arm is, how far it opens from the
/// way of the ribbon and how far apart the marks are (the design's
/// `--ep-flow-chevron-*`).
const CHEVRON_ARM: f32 = 10.0;
const CHEVRON_ANGLE_DEG: f32 = 40.0;
const CHEVRON_SPACING: f32 = 30.0;

fn marks_mut<R>(ui: &Ui, edit: impl FnOnce(&mut Marks) -> R) -> R {
    ui.data_mut(|data| edit(data.get_temp_mut_or_default::<Marks>(Id::new(MARKS))))
}

fn marks(ui: &Ui) -> Marks {
    ui.data(|data| data.get_temp::<Marks>(Id::new(MARKS))).unwrap_or_default()
}

/// Forgets what the previous frame recorded.
pub fn clear(ui: &Ui) {
    ui.data_mut(|data| data.remove::<Marks>(Id::new(MARKS)));
}

/// The part of `rect` that is in view in `ui`, when its middle is: a line or
/// a card scrolled out of its column takes no ribbon.
fn in_view(ui: &Ui, rect: Rect) -> Option<Rect> {
    let clip = ui.clip_rect();
    (rect.is_positive() && clip.contains(rect.center())).then(|| rect.intersect(clip))
}

/// Records the line of call site number `place` (0-based) of `group`.
pub fn remember_line(ui: &Ui, group: usize, place: usize, rect: Rect) {
    if let Some(rect) = in_view(ui, rect) {
        marks_mut(ui, |marks| marks.lines.push((group, place, rect)));
    }
}

/// Records where the card of the construct `key` is in `column`.
pub fn remember_card(ui: &Ui, column: u32, key: &str, rect: Rect) {
    let rect = rect.intersect(ui.clip_rect());
    if rect.is_positive() {
        marks_mut(ui, |marks| marks.cards.push((column, key.to_owned(), rect)));
    }
}

/// Records the card of `column` its ribbons land on by default.
pub fn remember_main(ui: &Ui, column: u32, rect: Rect) {
    let rect = rect.intersect(ui.clip_rect());
    if rect.is_positive() {
        marks_mut(ui, |marks| marks.mains.push((column, rect)));
    }
}

/// Records the callout box of the current place of `group`.
pub fn remember_callout(ui: &Ui, group: usize, rect: Rect, look: Callout) {
    if in_view(ui, rect).is_some() {
        marks_mut(ui, |marks| marks.callouts.push((group, rect, look)));
    }
}

/// The band from `from` (the line) to `to` (the card): it leaves the right
/// edge of `from`, enters the left edge of `to` and eases between the two
/// heights. When the card is to the left of the line the band goes the other
/// way: out of the left edge of the line and into the right edge of the
/// card. `None` when the two overlap side by side.
pub fn mesh(from: Rect, to: Rect, color: Color32) -> Option<(Mesh, [Vec<Pos2>; 2])> {
    if !from.is_positive() || !to.is_positive() {
        return None;
    }
    let (leave, land) = if to.left() > from.right() {
        (from.right(), to.left())
    } else if to.right() < from.left() {
        (from.left(), to.right())
    } else {
        return None;
    };
    // The band lands on the card's header, one line high like the source.
    let landing = Rect::from_min_size(to.min, egui::vec2(to.width(), from.height().min(to.height())));
    let mut mesh = Mesh::default();
    let (mut top, mut bottom) = (Vec::with_capacity(STEPS + 1), Vec::with_capacity(STEPS + 1));
    for step in 0..=STEPS {
        let t = step as f32 / STEPS as f32;
        let ease = t * t * (3.0 - 2.0 * t);
        let x = leave + (land - leave) * t;
        let y_top = from.top() + (landing.top() - from.top()) * ease;
        let y_bottom = from.bottom() + (landing.bottom() - from.bottom()) * ease;
        top.push(Pos2::new(x, y_top));
        bottom.push(Pos2::new(x, y_bottom));
        mesh.vertices.push(Vertex { pos: Pos2::new(x, y_top), uv: WHITE_UV, color });
        mesh.vertices.push(Vertex { pos: Pos2::new(x, y_bottom), uv: WHITE_UV, color });
        if step > 0 {
            let at = (step * 2) as u32;
            mesh.indices.extend_from_slice(&[at - 2, at - 1, at, at - 1, at + 1, at]);
        }
    }
    Some((mesh, [top, bottom]))
}

/// The marks along the middle of a band whose edges are `top` and `bottom`:
/// open chevrons that point from the line to the card, one every
/// [`CHEVRON_SPACING`], none near the ends. Each is no taller than the band.
pub fn chevrons(top: &[Pos2], bottom: &[Pos2]) -> Vec<[Pos2; 3]> {
    let middle: Vec<Pos2> = top.iter().zip(bottom).map(|(a, b)| a.lerp(*b, 0.5)).collect();
    let total: f32 = middle.windows(2).map(|pair| (pair[1] - pair[0]).length()).sum();
    let half = top.first().zip(bottom.first()).map_or(0.0, |(a, b)| (b.y - a.y).abs() * 0.5);
    let (sin, cos) = CHEVRON_ANGLE_DEG.to_radians().sin_cos();
    let arm = CHEVRON_ARM.min(half / sin.max(1e-3));
    let mut out = Vec::new();
    let (mut travelled, mut next) = (0.0, CHEVRON_SPACING * 0.5);
    for pair in middle.windows(2) {
        let step = pair[1] - pair[0];
        let length = step.length();
        if length < 1e-3 {
            continue;
        }
        while travelled + length >= next {
            if total - next > CHEVRON_SPACING * 0.3 {
                let along = step / length;
                let across = Vec2::new(-along.y, along.x);
                let at = pair[0] + along * (next - travelled);
                let back = at - along * arm * cos;
                out.push([back + across * arm * sin, at, back - across * arm * sin]);
            }
            next += CHEVRON_SPACING;
        }
        travelled += length;
    }
    out
}

/// The ends of the beam that joins the callout box to the edge of its line
/// on the side the ribbon to `to` leaves. `None` when the box already
/// touches that edge or the ribbon has no side to leave from.
pub fn beam(callout: Rect, line: Rect, to: Rect) -> Option<[Pos2; 2]> {
    let y = callout.center().y;
    let (from, edge) = if to.left() > line.right() {
        (callout.right(), line.right())
    } else if to.right() < line.left() {
        (callout.left(), line.left())
    } else {
        return None;
    };
    ((edge - from).abs() > 1.0).then_some([Pos2::new(from, y), Pos2::new(edge, y)])
}

fn paint_band(painter: &Painter, from: Rect, to: Rect, emphasis: Emphasis) {
    let Some((mesh, [top, bottom])) = mesh(from, to, emphasis.fill()) else { return };
    painter.add(Shape::mesh(mesh));
    let cue = Stroke::new(1.5_f32, emphasis.cue());
    for mark in chevrons(&top, &bottom) {
        painter.add(Shape::line(mark.to_vec(), cue));
    }
}

/// Paints the ribbons of this frame, clipped to `clip` (the area the columns
/// show in): one for each call site whose line is in view, the quiet ones
/// first and the one being read over them, to the card of what it uses when
/// that card is in the column the group lands in, and to that column's own
/// card otherwise. Then the beam from each current callout to its ribbon.
pub fn paint(ui: &Ui, painter: &Painter, clip: Rect, groups: &[Group]) {
    let marks = marks(ui);
    let painter = painter.with_clip_rect(clip);
    let landing = |group: &Group, place: usize| {
        let used = group.sites.get(place)?.to.as_str();
        marks
            .cards
            .iter()
            .find(|(column, key, _)| *column == group.lands && key == used)
            .map(|(_, _, rect)| *rect)
            .or_else(|| marks.mains.iter().find(|(column, _)| *column == group.lands).map(|(_, rect)| *rect))
    };
    let mut bands: Vec<(Emphasis, Rect, Rect)> = Vec::new();
    for (id, place, line) in &marks.lines {
        let Some(group) = groups.iter().find(|group| group.id == *id) else { continue };
        if let Some(to) = landing(group, *place) {
            bands.push((group.emphasis(*place), *line, to));
        }
    }
    bands.sort_by_key(|(emphasis, _, _)| *emphasis);
    for (emphasis, from, to) in bands {
        paint_band(&painter, from, to, emphasis);
    }
    for (id, callout, look) in &marks.callouts {
        let Some(group) = groups.iter().find(|group| group.id == *id) else { continue };
        let Some(place) = group.current else { continue };
        let line = marks.lines.iter().find(|(of, at, _)| of == id && *at == place).map(|(_, _, rect)| *rect);
        if let (Some(line), Some(to)) = (line, landing(group, place))
            && let Some(ends) = beam(*callout, line, to)
        {
            painter.line_segment(ends, Stroke::new(1.0_f32, look.colors().1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), egui::vec2(w, h))
    }

    #[test]
    fn a_ribbon_runs_from_the_marked_line_to_the_card() {
        let from = rect(0.0, 100.0, 200.0, 16.0);
        let to = rect(300.0, 40.0, 200.0, 120.0);
        let (mesh, [top, bottom]) = mesh(from, to, Color32::WHITE).unwrap();
        assert_eq!(mesh.vertices.len(), 2 * (STEPS + 1));
        assert_eq!(mesh.indices.len(), 6 * STEPS);
        assert_eq!(top.first().unwrap().x, 200.0, "leaves the right edge of the line");
        assert_eq!(top.last().unwrap().x, 300.0, "lands on the left edge of the card");
        assert_eq!(top.first().unwrap().y, 100.0);
        assert_eq!(top.last().unwrap().y, 40.0);
        assert_eq!(bottom.first().unwrap().y, 116.0);
        assert_eq!(bottom.last().unwrap().y, 56.0, "one line high, as the source");
        assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
    }

    #[test]
    fn a_ribbon_to_a_card_on_the_left_leaves_the_left_edge_of_the_line() {
        let from = rect(400.0, 100.0, 200.0, 16.0);
        let to = rect(0.0, 40.0, 300.0, 120.0);
        let (_, [top, _]) = mesh(from, to, Color32::WHITE).unwrap();
        assert_eq!(top.first().unwrap().x, 400.0);
        assert_eq!(top.last().unwrap().x, 300.0, "lands on the right edge of the card");
        assert_eq!((top.first().unwrap().y, top.last().unwrap().y), (100.0, 40.0));
    }

    #[test]
    fn the_beam_runs_from_the_callout_to_the_edge_the_ribbon_leaves() {
        let line = rect(0.0, 100.0, 200.0, 16.0);
        let callout = rect(60.0, 101.0, 40.0, 14.0);
        assert_eq!(beam(callout, line, rect(300.0, 40.0, 200.0, 120.0)), Some([Pos2::new(100.0, 108.0), Pos2::new(200.0, 108.0)]));
        assert_eq!(beam(callout, line, rect(-300.0, 40.0, 200.0, 120.0)), Some([Pos2::new(60.0, 108.0), Pos2::new(0.0, 108.0)]));
        assert_eq!(beam(callout, line, rect(50.0, 0.0, 100.0, 50.0)), None, "no ribbon, no beam");
        assert_eq!(beam(rect(160.0, 101.0, 40.0, 14.0), line, rect(300.0, 40.0, 200.0, 120.0)), None, "already at the edge");
    }

    #[test]
    fn no_ribbon_when_the_card_and_the_line_are_one_above_the_other() {
        let from = rect(0.0, 100.0, 200.0, 16.0);
        assert!(mesh(from, rect(150.0, 0.0, 100.0, 50.0), Color32::WHITE).is_none());
        assert!(mesh(from, Rect::NOTHING, Color32::WHITE).is_none());
    }

    #[test]
    fn the_marks_of_a_ribbon_point_from_the_line_to_the_card() {
        let from = rect(0.0, 100.0, 200.0, 16.0);
        let right = mesh(from, rect(320.0, 100.0, 200.0, 120.0), Color32::WHITE).unwrap().1;
        let marks = chevrons(&right[0], &right[1]);
        assert_eq!(marks.len(), 4, "120 px of ribbon, a mark every 30");
        assert!(marks.iter().all(|[arm, tip, other]| tip.x > arm.x && tip.x > other.x), "the tip leads to the right");
        assert!(marks.iter().all(|[arm, _, other]| (arm.y - other.y).abs() <= 16.0 + 1e-3), "no taller than the band");
        // A card on the left: the same marks the other way.
        let left = mesh(rect(320.0, 100.0, 200.0, 16.0), rect(0.0, 100.0, 200.0, 120.0), Color32::WHITE).unwrap().1;
        assert!(chevrons(&left[0], &left[1]).iter().all(|[arm, tip, _]| tip.x < arm.x));
    }

    #[test]
    fn the_emphases_are_the_designs_and_the_current_one_stands_out() {
        use Emphasis::*;
        assert_eq!([Receded, Connection, Step, Selected].map(Emphasis::alpha), [26, 77, 128, 140]);
        assert!(Receded < Connection && Connection < Step && Step < Selected, "the order they are painted in");
        assert_eq!(Step.color(), tokens().trace_gold);
        assert_eq!(Selected.color(), tokens().relative);
    }
}
