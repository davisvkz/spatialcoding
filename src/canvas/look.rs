//! What the canvas looks like in each mode. Classic reproduces Code Canvas
//! v2 and the four semantic levels the Etchpad, so the colors and strokes of
//! the canvas are chosen by the canvas mode. The chrome around the canvas
//! (toolbar, rails, panels) reads [`Theme`] and does not change with the mode.

use std::sync::OnceLock;

use egui::Color32;

use super::minimap::MinimapStyle;
use super::semantic::CanvasMode;
use crate::highlight::palette::SyntaxPalette;
use crate::ui::theme::Theme;

/// The font family of Classic code: egui's own monospace (Hack), which the
/// reference's `monospace` falls back to. `ui::icons::install` registers it.
pub const CLASSIC_CODE_FAMILY: &str = "classic-code";

/// A color at an opacity as a browser composites it: each channel times the
/// opacity, with no gamma. The reference is a web page, so a color measured
/// on it as "white at 7%" needs this; `Color32::from_rgba_unmultiplied` and
/// `from_white_alpha` premultiply in linear space and a faint color over a
/// dark canvas comes out several times brighter.
pub fn css_rgba(r: u8, g: u8, b: u8, alpha: u8) -> Color32 {
    let scaled = |channel: u8| ((channel as u16 * alpha as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(scaled(r), scaled(g), scaled(b), alpha)
}

/// A length given in world units and kept inside a range of screen pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scaled {
    pub world: f32,
    pub min: f32,
    pub max: f32,
}

impl Scaled {
    /// The same number of screen pixels at every zoom.
    pub const fn fixed(px: f32) -> Self {
        Self { world: 0.0, min: px, max: px }
    }

    pub fn px(self, zoom: f32) -> f32 {
        (self.world * zoom).clamp(self.min, self.max)
    }
}

#[derive(Debug, Clone)]
pub struct CanvasLook {
    /// The Classic canvas. Painters branch on it where Classic and the levels
    /// draw different things, not only different colors.
    pub classic: bool,
    pub canvas_bg: Color32,
    /// Only its color is read: the grid fades its own opacity with the zoom.
    pub grid_dot: Color32,
    pub node_bg: Color32,
    pub node_border: Color32,
    pub selected_border: Color32,
    pub node_stroke: Scaled,
    pub selected_stroke: Scaled,
    pub node_rounding: Scaled,
    /// Line numbers in the gutter of a file node.
    pub line_number: Color32,
    /// The colors of the code in a file node.
    pub syntax: SyntaxPalette,
    /// The font of the code and of its line numbers.
    pub code_family: egui::FontFamily,
    pub minimap: MinimapStyle,
}

impl CanvasLook {
    /// The look of a canvas mode: one for Classic, one for the four levels.
    pub fn for_mode(mode: CanvasMode) -> &'static CanvasLook {
        static CLASSIC: OnceLock<CanvasLook> = OnceLock::new();
        static LEVELS: OnceLock<CanvasLook> = OnceLock::new();
        if mode == CanvasMode::Classic {
            CLASSIC.get_or_init(Self::classic)
        } else {
            LEVELS.get_or_init(|| Self::levels(&Theme::dark()))
        }
    }

    /// The levels: the theme's canvas colors, with the strokes of a card.
    fn levels(theme: &Theme) -> Self {
        let stroke = Scaled { world: 1.5, min: 1.0, max: 1.5 };
        Self {
            classic: false,
            canvas_bg: theme.canvas_bg,
            grid_dot: theme.grid_dot,
            node_bg: theme.node_bg,
            node_border: theme.node_border,
            selected_border: theme.selected_border,
            node_stroke: stroke,
            selected_stroke: stroke,
            node_rounding: Scaled { world: 4.0, min: 1.0, max: 4.0 },
            line_number: theme.line_number,
            syntax: SyntaxPalette::Etchpad,
            code_family: egui::FontFamily::Monospace,
            minimap: MinimapStyle::levels(),
        }
    }

    /// Classic: measured on the captures of v2.codecanvas.app in
    /// `docs/codecanvas/img`. A node is a square box of the canvas color with
    /// a thin grey border; the selection is a wider pale blue one.
    fn classic() -> Self {
        Self {
            classic: true,
            canvas_bg: Color32::from_rgb(0x09, 0x09, 0x09),
            grid_dot: Color32::from_rgb(0x44, 0x44, 0x44),
            node_bg: Color32::from_rgb(0x09, 0x09, 0x09),
            node_border: Color32::from_rgb(0x36, 0x36, 0x36),
            selected_border: Color32::from_rgba_unmultiplied(0xAE, 0xD6, 0xFF, 128),
            node_stroke: Scaled::fixed(1.0),
            selected_stroke: Scaled::fixed(2.0),
            node_rounding: Scaled::fixed(0.0),
            line_number: Color32::from_rgb(0x3f, 0x3f, 0x46),
            syntax: SyntaxPalette::GithubDark,
            code_family: egui::FontFamily::Name(CLASSIC_CODE_FAMILY.into()),
            minimap: MinimapStyle::classic(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_css_color_is_premultiplied_without_gamma() {
        assert_eq!(css_rgba(255, 255, 255, 18).to_array(), [18, 18, 18, 18]);
        assert_eq!(css_rgba(0x3B, 0x82, 0xF6, 77).to_array(), [18, 39, 74, 77]);
        assert_eq!(css_rgba(10, 20, 30, 255), Color32::from_rgb(10, 20, 30));
        // egui's own constructor is far brighter at a low opacity.
        assert!(Color32::from_rgba_unmultiplied(255, 255, 255, 18).r() > 60);
    }

    #[test]
    fn the_levels_look_is_the_theme_as_it_was() {
        let theme = Theme::dark();
        for mode in [CanvasMode::Architecture, CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
            let look = CanvasLook::for_mode(mode);
            assert!(!look.classic);
            assert_eq!(look.canvas_bg, theme.canvas_bg);
            assert_eq!(look.node_bg, theme.node_bg);
            assert_eq!(look.node_border, theme.node_border);
            assert_eq!(look.selected_border, theme.selected_border);
            assert_eq!(look.line_number, theme.line_number);
            assert_eq!(look.syntax, SyntaxPalette::Etchpad);
            assert_eq!(look.code_family, egui::FontFamily::Monospace);
            // The strokes the painters used before the look existed.
            for zoom in [0.1_f32, 0.5, 1.0] {
                assert_eq!(look.node_stroke.px(zoom), (1.5 * zoom).clamp(1.0, 1.5));
                assert_eq!(look.selected_stroke.px(zoom), look.node_stroke.px(zoom));
                assert_eq!(look.node_rounding.px(zoom), (4.0 * zoom).clamp(1.0, 4.0));
            }
        }
    }

    #[test]
    fn the_classic_look_has_the_measured_reference_colors() {
        let look = CanvasLook::for_mode(CanvasMode::Classic);
        assert!(look.classic);
        assert_eq!(look.canvas_bg, Color32::from_rgb(9, 9, 9));
        assert_eq!(look.node_bg, look.canvas_bg, "a node is seen by its border only");
        assert_eq!(look.node_border, Color32::from_rgb(0x36, 0x36, 0x36));
        assert_eq!(look.syntax, SyntaxPalette::GithubDark, "code in GitHub Dark");
        assert_eq!(look.code_family, egui::FontFamily::Name(CLASSIC_CODE_FAMILY.into()));
        // A square 1 px box, 2 px when selected, at every zoom.
        for zoom in [0.01_f32, 0.3, 1.0] {
            assert_eq!(look.node_stroke.px(zoom), 1.0);
            assert_eq!(look.selected_stroke.px(zoom), 2.0);
            assert_eq!(look.node_rounding.px(zoom), 0.0);
        }
    }

    #[test]
    fn the_look_follows_the_mode() {
        assert!(std::ptr::eq(CanvasLook::for_mode(CanvasMode::Code), CanvasLook::for_mode(CanvasMode::Module)));
        assert!(!std::ptr::eq(CanvasLook::for_mode(CanvasMode::Classic), CanvasLook::for_mode(CanvasMode::Code)));
    }
}
