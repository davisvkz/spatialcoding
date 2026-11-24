//! The context bar over a block: what to do with the construct the pointer
//! rests on at the Module and Code levels.
//!
//! **Explore** selects it and brings it to the middle of the canvas;
//! **Callers** and **Dependencies** select it and show the Dependency Edges
//! panel's Trace, incoming or outgoing. The bar is shown once the pointer has
//! rested on the block for [`DELAY`] seconds and stays while the pointer is on
//! the bar.

use egui::{Pos2, Rect, Vec2};

use crate::state::{AppState, HoverBar, HoverTarget};
use crate::ui::icons;

/// Seconds the pointer rests on a block before the bar appears.
pub const DELAY: f64 = 0.4;

/// Space between the bar and the card, and the slack around the bar in which
/// the pointer still counts as on it.
const GAP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarAction {
    Explore,
    Callers,
    Dependencies,
}

impl BarAction {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Explore, icons::FOCUS, "Explore"),
        (Self::Callers, icons::ARROW_LEFT_TO_LINE, "Callers"),
        (Self::Dependencies, icons::ARROW_RIGHT_TO_LINE, "Dependencies"),
    ];
}

/// Whether two targets are the same block of the same file.
fn same_block(a: &HoverTarget, b: &HoverTarget) -> bool {
    a.symbol.node_id == b.symbol.node_id && a.symbol.name_span == b.symbol.name_span
}

/// Follows the pointer: `candidate` is the block under it (none when the
/// pointer is busy or off the blocks). Arriving on another block restarts the
/// wait; staying on the same one keeps it; being on the bar changes nothing.
pub fn track(bar: &mut HoverBar, candidate: Option<HoverTarget>, pointer: Option<Pos2>, now: f64) {
    let on_bar = pointer
        .zip(bar.bar)
        .is_some_and(|(pointer, rect)| rect.expand(GAP + 2.0).contains(pointer));
    if on_bar && bar.target.is_some() {
        return;
    }
    match (candidate, bar.target.as_mut()) {
        (Some(found), Some(current)) if same_block(current, &found) => current.card = found.card,
        (Some(found), _) => {
            bar.target = Some(found);
            bar.since = now;
            bar.bar = None;
        }
        (None, _) => {
            bar.target = None;
            bar.bar = None;
        }
    }
}

/// Seconds left before the bar shows; zero or less once it should be there.
pub fn wait_left(bar: &HoverBar, now: f64) -> Option<f64> {
    bar.target.as_ref().map(|_| bar.since + DELAY - now)
}

/// Where the bar goes: above the card's left edge, kept inside the canvas
/// (below the card when there is no room above).
pub fn bar_position(card: Rect, canvas: Rect, size: Vec2) -> Pos2 {
    let above = card.top() - size.y - GAP;
    let y = if above >= canvas.top() { above } else { card.bottom() + GAP };
    let x = card.left().clamp(canvas.left(), (canvas.right() - size.x).max(canvas.left()));
    Pos2::new(x, y.min(canvas.bottom() - size.y).max(canvas.top()))
}

/// The layer the bar is drawn on.
pub fn layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("hover_bar"))
}

/// Draws the bar when it is due and returns the button pressed.
pub fn show(ctx: &egui::Context, state: &mut AppState, now: f64) -> Option<(BarAction, HoverTarget)> {
    let target = state.hover_bar.target.clone()?;
    if wait_left(&state.hover_bar, now).is_none_or(|left| left > 0.0) {
        return None;
    }
    let canvas = state.canvas_rect;
    let size = Vec2::new(3.0 * 26.0 + 14.0, 32.0);
    let pos = bar_position(target.card, canvas, size);
    let mut pressed = None;
    let area = egui::Area::new(egui::Id::new("hover_bar"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(4)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (action, glyph, label) in BarAction::ALL {
                        if icons::toolbar_icon_button(ui, glyph, label, false).clicked() {
                            pressed = Some(action);
                        }
                    }
                });
            });
        });
    state.hover_bar.bar = Some(area.response.rect);
    pressed.map(|action| (action, target))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::dependencies::LineSpan;
    use crate::edges::edge_store::NameSpan;
    use crate::nodes::selection::SelectedSymbol;

    fn target(node: u64, line: usize) -> HoverTarget {
        HoverTarget {
            symbol: SelectedSymbol {
                node_id: node,
                name_span: NameSpan { line, start_byte: 4, end_byte: 8 },
                span: LineSpan { start: line, end: line + 2 },
                label: "method".into(),
            },
            card: Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(120.0, 40.0)),
        }
    }

    #[test]
    fn the_bar_waits_for_the_pointer_to_rest_and_restarts_on_another_block() {
        let mut bar = HoverBar::default();
        assert_eq!(wait_left(&bar, 0.0), None, "nothing under the pointer");
        track(&mut bar, Some(target(1, 3)), Some(Pos2::new(110.0, 210.0)), 10.0);
        assert!((wait_left(&bar, 10.1).unwrap() - 0.3).abs() < 1e-9);
        assert!(wait_left(&bar, 10.5).unwrap() <= 0.0, "due after the delay");
        // The same block keeps the clock, whatever its card does.
        let mut moved = target(1, 3);
        moved.card = moved.card.translate(Vec2::new(5.0, 0.0));
        track(&mut bar, Some(moved.clone()), Some(Pos2::new(115.0, 210.0)), 10.6);
        assert_eq!(bar.since, 10.0);
        assert_eq!(bar.target.as_ref().unwrap().card, moved.card);
        // Another block restarts it; none removes the bar.
        track(&mut bar, Some(target(1, 9)), Some(Pos2::new(110.0, 300.0)), 11.0);
        assert_eq!(bar.since, 11.0);
        track(&mut bar, None, Some(Pos2::new(900.0, 900.0)), 12.0);
        assert!(bar.target.is_none() && bar.bar.is_none());
    }

    #[test]
    fn the_pointer_on_the_bar_keeps_it() {
        let mut bar = HoverBar::default();
        track(&mut bar, Some(target(1, 3)), Some(Pos2::new(110.0, 210.0)), 0.0);
        bar.bar = Some(Rect::from_min_size(Pos2::new(100.0, 160.0), Vec2::new(92.0, 32.0)));
        // The pointer left the block for the bar: no candidate, still on the bar.
        track(&mut bar, None, Some(Pos2::new(120.0, 170.0)), 1.0);
        assert!(bar.target.is_some() && bar.bar.is_some());
        // Off both: gone.
        track(&mut bar, None, Some(Pos2::new(600.0, 600.0)), 1.5);
        assert!(bar.target.is_none());
    }

    #[test]
    fn the_bar_sits_above_the_card_inside_the_canvas() {
        let canvas = Rect::from_min_size(Pos2::new(50.0, 50.0), Vec2::new(800.0, 600.0));
        let size = Vec2::new(92.0, 32.0);
        let card = Rect::from_min_size(Pos2::new(100.0, 200.0), Vec2::new(120.0, 40.0));
        assert_eq!(bar_position(card, canvas, size), Pos2::new(100.0, 200.0 - 32.0 - GAP));
        // No room above: below the card.
        let high = Rect::from_min_size(Pos2::new(100.0, 55.0), Vec2::new(120.0, 40.0));
        assert_eq!(bar_position(high, canvas, size).y, high.bottom() + GAP);
        // Near the right edge: pulled back in.
        let right = Rect::from_min_size(Pos2::new(820.0, 200.0), Vec2::new(120.0, 40.0));
        assert_eq!(bar_position(right, canvas, size).x, canvas.right() - size.x);
    }
}
