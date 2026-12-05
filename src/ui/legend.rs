//! The legend of the semantic levels: what each kind of wire looks like and
//! which color is which kind of construct. A small button at the bottom left
//! of the canvas opens it; it is shown at every detail level, with its own
//! edge settings panel.

use egui::{vec2, Color32, Pos2, Rect, RichText, Sense, Stroke, Ui};

use crate::canvas::scope_palette::scope_palette;
use crate::edges::wires::{self, WireColors};
use crate::model::Hue;
use crate::ui::theme::Theme;
use crate::ui::widgets::caps_label;

/// The kinds of wire, in the order the legend lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sample {
    Direct,
    Bridge,
    Cycle,
    Trace,
}

impl Sample {
    pub const ALL: [Self; 4] = [Self::Direct, Self::Bridge, Self::Cycle, Self::Trace];

    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "Direct: one construct uses another",
            Self::Bridge => "Bridge: a long wire, only its ends",
            Self::Cycle => "Cycle: the use goes back",
            Self::Trace => "Traced path",
        }
    }

    fn colors(self) -> WireColors {
        match self {
            Self::Direct | Self::Bridge => WireColors::normal(),
            Self::Cycle => WireColors::cycle(),
            Self::Trace => WireColors::trace(),
        }
    }
}

/// The construct colors the legend names.
pub const HUES: [(Hue, &str); 7] = [
    (Hue::Type, "struct"),
    (Hue::Enum, "enum"),
    (Hue::Trait, "trait"),
    (Hue::Impl, "impl"),
    (Hue::Method, "function"),
    (Hue::Field, "field"),
    (Hue::Module, "module"),
];

const SAMPLE_SIZE: egui::Vec2 = vec2(46.0, 14.0);

/// Size of the closed legend (its button) and of the open one.
const CLOSED: egui::Vec2 = vec2(64.0, 24.0);
const OPEN: egui::Vec2 = vec2(286.0, 206.0);
/// The room the legend takes from the left edge of the canvas when open.
pub const WIDTH: f32 = OPEN.x + 20.0;

/// Draws the legend at the bottom left of `canvas`: the button, and the
/// panel above it while `open`. It is laid out in the canvas's own `ui`, at a
/// fixed size, so opening it does not ask for a frame to measure it.
pub fn draw(ui: &mut Ui, canvas: Rect, theme: &Theme, open: &mut bool) {
    let size = if *open { OPEN } else { CLOSED };
    let rect = Rect::from_min_size(canvas.left_bottom() + vec2(10.0, -10.0 - size.y), size);
    if !canvas.contains_rect(rect) {
        return;
    }
    ui.painter().rect(
        rect,
        8.0,
        theme.panel_bg,
        Stroke::new(1.0_f32, theme.node_border),
        egui::StrokeKind::Inside,
    );
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(8.0, 4.0)))
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    content.spacing_mut().item_spacing = vec2(6.0, 4.0);
    if *open {
        panel(&mut content, theme);
        content.add_space(2.0);
    }
    let text = if *open { "Hide legend" } else { "Legend" };
    if content
        .add(
            egui::Button::new(RichText::new(text).size(10.5).color(theme.text_secondary))
                .frame(false),
        )
        .clicked()
    {
        *open = !*open;
    }
}

fn panel(ui: &mut Ui, theme: &Theme) {
    caps_label(ui, "WIRES", theme.text_muted);
    for sample in Sample::ALL {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(SAMPLE_SIZE, Sense::hover());
            paint_sample(ui.painter(), rect, sample);
            ui.label(
                RichText::new(sample.label())
                    .size(10.5)
                    .color(theme.text_secondary),
            );
        });
    }
    ui.add_space(2.0);
    caps_label(ui, "CONSTRUCTS", theme.text_muted);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(262.0);
        for (hue, name) in HUES {
            let palette = scope_palette(hue);
            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect(
                rect,
                2.0,
                palette.bg,
                Stroke::new(1.5_f32, palette.border),
                egui::StrokeKind::Inside,
            );
            ui.label(RichText::new(name).size(10.5).color(palette.text));
            ui.add_space(4.0);
        }
    });
}

/// A short wire of the kind, with its arrow head.
fn paint_sample(painter: &egui::Painter, rect: Rect, sample: Sample) {
    let colors = sample.colors();
    let (left, right) = (rect.left_center(), rect.right_center() - vec2(2.0, 0.0));
    let line = |from: Pos2, to: Pos2, color: Color32| {
        painter.line_segment([from, to], Stroke::new(2.0_f32, color))
    };
    let at = |t: f32| left + (right - left) * t;
    match sample {
        Sample::Bridge => {
            line(at(0.0), at(wires::STUB_FRACTION), colors.start);
            line(at(1.0 - wires::STUB_FRACTION), at(1.0), colors.end);
        }
        Sample::Cycle => {
            // The loop: out, down, back and in.
            let (top, bottom) = (rect.top() + 3.0, rect.bottom() - 2.0);
            let points = [
                Pos2::new(rect.center().x, top),
                Pos2::new(rect.right() - 4.0, top),
                Pos2::new(rect.right() - 4.0, bottom),
                Pos2::new(rect.left() + 4.0, bottom),
                Pos2::new(rect.left() + 4.0, top),
                Pos2::new(rect.center().x - 6.0, top),
            ];
            for (index, pair) in points.windows(2).enumerate() {
                line(pair[0], pair[1], colors.at(index as f32 / 4.0));
            }
            if let Some(head) = wires::arrow_head(points[4], points[5], 0.8) {
                painter.add(egui::Shape::line(
                    head.to_vec(),
                    Stroke::new(1.5_f32, colors.end),
                ));
            }
            return;
        }
        Sample::Direct | Sample::Trace => {
            const STEPS: usize = 8;
            for step in 0..STEPS {
                let (a, b) = (step as f32 / STEPS as f32, (step + 1) as f32 / STEPS as f32);
                line(at(a), at(b), colors.at(a));
            }
        }
    }
    if let Some(head) = wires::arrow_head(left, right, 0.8) {
        painter.add(egui::Shape::line(
            head.to_vec(),
            Stroke::new(1.5_f32, colors.end),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_legend_names_every_kind_of_wire_and_tells_them_apart_by_color() {
        let labels: Vec<&str> = Sample::ALL.iter().map(|sample| sample.label()).collect();
        assert!(labels.iter().all(|label| !label.is_empty()));
        let unique: std::collections::HashSet<_> = labels.iter().collect();
        assert_eq!(unique.len(), Sample::ALL.len());
        // A cycle, the traced path and a direct wire end in different colors.
        let ends = [Sample::Direct, Sample::Cycle, Sample::Trace].map(|sample| sample.colors().end);
        assert!(ends[0] != ends[1] && ends[1] != ends[2] && ends[0] != ends[2]);
        assert_eq!(
            Sample::Bridge.colors(),
            Sample::Direct.colors(),
            "a bridge is a direct wire with its middle hidden"
        );
    }

    #[test]
    fn the_construct_colors_of_the_legend_are_all_different() {
        let borders: std::collections::HashSet<_> = HUES
            .iter()
            .map(|(hue, _)| scope_palette(*hue).border)
            .collect();
        assert_eq!(borders.len(), HUES.len());
    }
}
