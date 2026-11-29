//! Painting helpers of the scope cards: the side stripe, the hatching of a
//! constructor, the dashed outline of an inferred scope, the focus ring and
//! the folded corner of a file. They only draw; which card gets which is
//! decided by the caller from the construct and the detail level.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

use crate::model::{Construct, ConstructKind};
use crate::ui::tokens::{
    FILE_FOLD, FOCUS_RING_GAP, FOCUS_RING_WIDTH, HATCH_ALPHA, HATCH_PERIOD, HATCH_STROKE, LevelGeometry, tokens,
};

/// Width in screen pixels of a card's side stripe: the field stripe for a
/// field or a variant, the function stripe for the rest.
pub fn stripe_width(kind: ConstructKind, geometry: LevelGeometry, zoom: f32) -> f32 {
    let world = match kind {
        ConstructKind::Field | ConstructKind::Variant => geometry.field_stripe,
        _ => geometry.stripe,
    };
    geometry.px(world, zoom)
}

/// Whether the design draws the construct as a constructor (a hatched card).
/// The model has no constructor kind: a function or method named `new` is
/// the approximation, which is what the reference map hatches.
pub fn is_constructor(construct: &Construct) -> bool {
    matches!(construct.kind, ConstructKind::Function | ConstructKind::Method) && construct.name == "new"
}

/// The stripe along the left edge of `rect`, inside its border.
pub fn paint_stripe(painter: &Painter, rect: Rect, width: f32, color: Color32) {
    if width < 1.0 || rect.width() <= width * 3.0 || rect.height() < 2.0 {
        return;
    }
    let stripe = Rect::from_min_max(rect.min, Pos2::new(rect.left() + width, rect.bottom()));
    painter.rect_filled(stripe, 0.0, color);
}

/// Diagonal stripes at 45° across `rect`, clipped to it: the constructor's
/// texture. Skipped when the period would be under 3 px (too small to read).
pub fn paint_hatch(painter: &Painter, rect: Rect, zoom: f32) {
    let period = HATCH_PERIOD * zoom;
    if period < 3.0 || !rect.is_positive() || !painter.clip_rect().intersects(rect) {
        return;
    }
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let stroke = Stroke::new(
        (HATCH_STROKE * zoom).max(1.0),
        Color32::from_white_alpha(HATCH_ALPHA),
    );
    let (width, height) = (rect.width(), rect.height());
    let lines = ((width + height) / period).ceil() as usize;
    // One line is far more than a frame needs at any zoom; bail out instead.
    if lines > 400 {
        return;
    }
    for i in 0..=lines {
        let x = rect.left() - height + i as f32 * period;
        clip.line_segment([Pos2::new(x, rect.bottom()), Pos2::new(x + height, rect.top())], stroke);
    }
}

/// A dashed outline, for a scope that is inferred and not written in the code.
pub fn paint_dashed_rect(painter: &Painter, rect: Rect, stroke: Stroke) {
    let dash = (6.0 * stroke.width).max(4.0);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    for pair in corners.windows(2) {
        painter.add(Shape::dashed_line(&[pair[0], pair[1]], stroke, dash, dash * 0.6));
    }
}

/// The ring around the focused scope: outside the card, with a gap.
pub fn paint_focus_ring(painter: &Painter, rect: Rect, zoom: f32) {
    let gap = (FOCUS_RING_GAP * zoom).max(1.0);
    painter.rect_stroke(
        rect.expand(gap),
        3.0,
        Stroke::new((FOCUS_RING_WIDTH * zoom).max(1.5), tokens().focus),
        StrokeKind::Outside,
    );
}

/// The folded top-right corner of a file card: the corner is cut with the
/// canvas color and a lighter triangle shows the fold.
pub fn paint_file_fold(painter: &Painter, rect: Rect, zoom: f32, canvas: Color32, fold: Color32) {
    let size = (FILE_FOLD * zoom).min(rect.width() * 0.4).min(rect.height() * 0.4);
    if size < 3.0 {
        return;
    }
    let (right, top) = (rect.right(), rect.top());
    painter.add(Shape::convex_polygon(
        vec![Pos2::new(right - size, top), Pos2::new(right, top), Pos2::new(right, top + size)],
        canvas,
        Stroke::NONE,
    ));
    painter.add(Shape::convex_polygon(
        vec![Pos2::new(right - size, top), Pos2::new(right - size, top + size), Pos2::new(right, top + size)],
        fold,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_and_variants_have_the_wider_stripe() {
        let code = LevelGeometry::CODE;
        assert_eq!(stripe_width(ConstructKind::Method, code, 1.0), 4.0);
        assert_eq!(stripe_width(ConstructKind::Field, code, 1.0), 6.0);
        assert_eq!(stripe_width(ConstructKind::Variant, code, 1.0), 6.0);
        // At Module the stripe is 12 px × 0.3, scaled by the zoom.
        let module = stripe_width(ConstructKind::Method, LevelGeometry::MODULE, 1.0);
        assert!((module - 3.6).abs() < 1e-5);
    }
}
