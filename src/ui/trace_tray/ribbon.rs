//! The ribbon between the line of a call site and the card it reaches: a
//! band that leaves the marked line, crosses the gutter and lands on the
//! other card. The cards record where they are while they draw (the
//! columns scroll on their own, so only the screen rects of this frame mean
//! anything) and the band is painted once all of them have.

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Id, Painter, Pos2, Rect, Shape, Stroke, Ui};

use crate::ui::tokens::{tokens, with_alpha};

/// The line of the call site that is marked, in the card that has it.
pub const MARKED_LINE: &str = "trace-ribbon-marked-line";
/// The card the call site reaches when it is the traced construct's.
pub const PRIMARY_CARD: &str = "trace-ribbon-primary-card";
/// The card the call site reaches when it is the focused caller or dependency's.
pub const FOCUSED_CARD: &str = "trace-ribbon-focused-card";

/// The callout of the current call site: the box over the name.
pub const CALLOUT: &str = "trace-ribbon-callout";
/// The look that callout was drawn in.
pub const CALLOUT_LOOK: &str = "trace-ribbon-callout-look";

/// The lines of the other call sites, by which place each is.
const SITE_LINES: &str = "trace-ribbon-site-lines";
/// The cards of the primary column, by the key of their construct.
const CARDS: &str = "trace-ribbon-cards";

/// How strong the ribbon of the current call site is, and the others'.
pub const CURRENT_ALPHA: u8 = 140;
pub const OTHER_ALPHA: u8 = 26;
const _: () = assert!(CURRENT_ALPHA > OTHER_ALPHA * 4, "the current ribbon stands out");

/// Segments of a ribbon; enough for the curve to look smooth.
const STEPS: usize = 24;

fn key(name: &str) -> Id {
    Id::new(name)
}

/// Forgets what the previous frame recorded.
pub fn clear(ui: &Ui) {
    ui.data_mut(|data| {
        for name in [MARKED_LINE, PRIMARY_CARD, FOCUSED_CARD, CALLOUT] {
            data.remove::<Rect>(key(name));
        }
        data.remove::<crate::ui::tokens::Callout>(key(CALLOUT_LOOK));
        data.remove::<Vec<(usize, Rect)>>(key(SITE_LINES));
        data.remove::<Vec<(String, Rect)>>(key(CARDS));
    });
}

/// Records the line of call site number `place` (0-based).
pub fn remember_site(ui: &Ui, place: usize, rect: Rect) {
    ui.data_mut(|data| data.get_temp_mut_or_default::<Vec<(usize, Rect)>>(key(SITE_LINES)).push((place, rect)));
}

/// Records where the card of the construct `card` is.
pub fn remember_card(ui: &Ui, card: &str, rect: Rect) {
    ui.data_mut(|data| data.get_temp_mut_or_default::<Vec<(String, Rect)>>(key(CARDS)).push((card.to_owned(), rect)));
}

fn site_lines(ui: &Ui) -> Vec<(usize, Rect)> {
    ui.data(|data| data.get_temp::<Vec<(usize, Rect)>>(key(SITE_LINES))).unwrap_or_default()
}

fn card_rect(ui: &Ui, card: &str) -> Option<Rect> {
    ui.data(|data| data.get_temp::<Vec<(String, Rect)>>(key(CARDS)))?.into_iter().find(|(name, _)| name == card).map(|(_, rect)| rect)
}

/// Records where something is on the screen this frame.
pub fn remember(ui: &Ui, name: &str, rect: Rect) {
    ui.data_mut(|data| data.insert_temp(key(name), rect));
}

pub fn recall(ui: &Ui, name: &str) -> Option<Rect> {
    ui.data(|data| data.get_temp::<Rect>(key(name)))
}

/// The band from `from` (the marked line) to `to` (the card): it leaves the
/// right edge of `from`, enters the left edge of `to` and eases between the
/// two heights. When the card is to the left of the line the band goes the
/// other way: out of the left edge of the line and into the right edge of the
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

fn paint_band(painter: &Painter, from: Rect, to: Rect, alpha: u8) {
    let color = tokens().relative;
    let Some((mesh, [top, bottom])) = mesh(from, to, with_alpha(color, alpha)) else { return };
    painter.add(Shape::mesh(mesh));
    let stroke = Stroke::new(1.0_f32, with_alpha(color, alpha.saturating_add(alpha / 2).max(60)));
    painter.add(Shape::line(top, stroke));
    painter.add(Shape::line(bottom, stroke));
}

/// Paints the ribbons of this frame, clipped to `clip` (the area the columns
/// show in): one for each call site whose line is in view, faint, and the
/// current one over them. `current` is the place of the current call site
/// and `to_name` the card it reaches; `card_of` says which card another call
/// site reaches, by the key of its construct, when that card is listed.
pub fn paint(ui: &Ui, painter: &Painter, clip: Rect, to_name: &str, current: usize, card_of: &dyn Fn(usize) -> Option<String>) {
    let painter = painter.with_clip_rect(clip);
    let reached = recall(ui, to_name);
    for (place, line) in site_lines(ui) {
        if place == current {
            continue;
        }
        let to = card_of(place).and_then(|card| card_rect(ui, &card)).or(reached);
        if let Some(to) = to {
            paint_band(&painter, line, to, OTHER_ALPHA);
        }
    }
    if let (Some(from), Some(to)) = (recall(ui, MARKED_LINE), reached) {
        paint_band(&painter, from, to, CURRENT_ALPHA);
        // The beam: from the name to the edge of the line the ribbon leaves.
        let look = ui.data(|data| data.get_temp::<crate::ui::tokens::Callout>(key(CALLOUT_LOOK)));
        if let (Some(callout), Some(look)) = (recall(ui, CALLOUT), look)
            && let Some(ends) = beam(callout, from, to)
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
}
