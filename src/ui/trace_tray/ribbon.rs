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

/// Segments of a ribbon; enough for the curve to look smooth.
const STEPS: usize = 24;

fn key(name: &str) -> Id {
    Id::new(name)
}

/// Forgets what the previous frame recorded.
pub fn clear(ui: &Ui) {
    ui.data_mut(|data| {
        for name in [MARKED_LINE, PRIMARY_CARD, FOCUSED_CARD] {
            data.remove::<Rect>(key(name));
        }
    });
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
/// two heights. `None` when `to` is not to the right of `from`.
pub fn mesh(from: Rect, to: Rect, color: Color32) -> Option<(Mesh, [Vec<Pos2>; 2])> {
    if to.left() <= from.right() || !from.is_positive() || !to.is_positive() {
        return None;
    }
    // The band lands on the card's header, one line high like the source.
    let landing = Rect::from_min_size(to.min, egui::vec2(to.width(), from.height().min(to.height())));
    let mut mesh = Mesh::default();
    let (mut top, mut bottom) = (Vec::with_capacity(STEPS + 1), Vec::with_capacity(STEPS + 1));
    for step in 0..=STEPS {
        let t = step as f32 / STEPS as f32;
        let ease = t * t * (3.0 - 2.0 * t);
        let x = from.right() + (landing.left() - from.right()) * t;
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

/// Paints the ribbon of this frame, if both ends were recorded, clipped to
/// `clip` (the area the columns show in).
pub fn paint(ui: &Ui, painter: &Painter, clip: Rect, to_name: &str) {
    let (Some(from), Some(to)) = (recall(ui, MARKED_LINE), recall(ui, to_name)) else { return };
    let color = tokens().relative;
    let Some((mesh, [top, bottom])) = mesh(from, to, with_alpha(color, 77)) else { return };
    let painter = painter.with_clip_rect(clip);
    painter.add(Shape::mesh(mesh));
    let stroke = Stroke::new(1.0_f32, with_alpha(color, 140));
    painter.add(Shape::line(top, stroke));
    painter.add(Shape::line(bottom, stroke));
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
    fn no_ribbon_when_the_card_is_not_to_the_right() {
        let from = rect(0.0, 100.0, 200.0, 16.0);
        assert!(mesh(from, rect(150.0, 0.0, 100.0, 50.0), Color32::WHITE).is_none());
        assert!(mesh(from, Rect::NOTHING, Color32::WHITE).is_none());
    }
}
