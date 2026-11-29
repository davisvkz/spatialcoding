//! Small widgets of the design shared by the panels: a pill (`chip`), a key
//! cap (`kbd`), a dashed frame, a spaced mono caption and the bar that marks
//! the active row. They only draw; the text they show is whatever the caller
//! passes, so a test that finds a label by its text still finds it.

use egui::{Color32, Margin, Painter, Rect, Response, RichText, Stroke, Ui};

use crate::canvas::card_style::paint_dashed_rect;
use crate::ui::tokens::with_alpha;

/// Width of the bar that marks the active row of a list.
pub const ROW_BAR_WIDTH: f32 = 3.0;

/// A pill: `text` in mono on a fill and an outline of `color` at low alpha.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    egui::Frame::NONE
        .fill(with_alpha(color, 36))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 120)))
        .corner_radius(999.0)
        .inner_margin(Margin::symmetric(8, 1))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).monospace().size(11.0).color(color)).wrap_mode(egui::TextWrapMode::Extend));
        })
        .response
}

/// A key cap: `text` in mono inside a 1 px box (`Filter`, `1/4`, a shortcut).
pub fn kbd(ui: &mut Ui, text: &str, color: Color32) -> Response {
    egui::Frame::NONE
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 110)))
        .corner_radius(4.0)
        .inner_margin(Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).monospace().size(10.5).color(color)).wrap_mode(egui::TextWrapMode::Extend));
        })
        .response
}

/// A frame with a dashed outline of `color`, for a notice that is not a
/// widget of its own (the trace's relative-focus notice).
pub fn dashed_frame<R>(ui: &mut Ui, color: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = egui::Frame::NONE
        .fill(with_alpha(color, 18))
        .corner_radius(6.0)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, add);
    paint_dashed_rect(ui.painter(), shown.response.rect, Stroke::new(1.0_f32, with_alpha(color, 140)));
    shown.inner
}

/// A caption in spaced mono (`ON CANVAS (1)`, `CALLERS · 5`).
pub fn caps_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    ui.label(RichText::new(text).monospace().strong().size(10.5).extra_letter_spacing(1.2).color(color))
}

/// The bar along the left edge of `rect` that marks the active row.
pub fn row_bar(painter: &Painter, rect: Rect, color: Color32) {
    painter.rect_filled(Rect::from_min_size(rect.min, egui::vec2(ROW_BAR_WIDTH, rect.height())), 0.0, color);
}
