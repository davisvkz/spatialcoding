//! Design tokens: the colors and measures of the Etchpad-style design.
//!
//! Every value is a parameter, not an asset: colors are OKLCH recipes
//! converted to sRGB by [`oklch`], measures are pixels at zoom 1. The
//! reference is the "Componentes Etchpad" canvas and
//! `docs/etchpad/prototipo/08-visual-e-tokens.md`. [`Theme`](super::theme::Theme)
//! and the painters read from here so a color is defined once.

use std::sync::OnceLock;

use egui::Color32;

use crate::canvas::scope_palette::oklch;
use crate::canvas::semantic::CanvasMode;

/// `color` with its alpha replaced (0..=255), without premultiplying.
pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

/// `color` at an opacity as a browser composites it: each channel times the
/// opacity, with no gamma. The colors measured on the design are a web
/// page's, so "info at 10%" needs this: [`with_alpha`] premultiplies in
/// linear space and a faint wash over a dark surface comes out several times
/// brighter.
pub fn css_alpha(color: Color32, alpha: u8) -> Color32 {
    let scaled = |channel: u8| ((channel as u16 * alpha as u16 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(
        scaled(color.r()),
        scaled(color.g()),
        scaled(color.b()),
        alpha,
    )
}

/// The look of a callout: the box over the name at a call site of the trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callout {
    /// The current call site, read from the step before on the trail.
    Focus,
    /// Another call site of the same perspective.
    Member,
    /// The current call site of the caller or dependency that was picked.
    Relative,
}

impl Callout {
    /// The fill and the stroke of the box.
    pub fn colors(self) -> (Color32, Color32) {
        let tokens = tokens();
        match self {
            Self::Focus => (with_alpha(tokens.focus, 18), with_alpha(tokens.focus, 140)),
            Self::Member => (
                with_alpha(Color32::WHITE, 10),
                with_alpha(Color32::WHITE, 89),
            ),
            Self::Relative => (
                with_alpha(tokens.relative, 18),
                with_alpha(tokens.relative, 140),
            ),
        }
    }

    /// The fill and the stroke of the box under the pointer.
    pub fn hover_colors(self) -> (Color32, Color32) {
        let tokens = tokens();
        match self {
            Self::Focus => (
                css_alpha(oklch(0.80, 0.15, 220.0), 51),
                css_alpha(oklch(0.86, 0.13, 220.0), 242),
            ),
            Self::Member => (
                css_alpha(Color32::WHITE, 31),
                css_alpha(Color32::WHITE, 204),
            ),
            Self::Relative => (
                css_alpha(tokens.relative, 51),
                css_alpha(tokens.relative, 242),
            ),
        }
    }
}

/// Every color token. Get the shared instance with [`tokens`].
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    // -- Surfaces, from the darkest chrome to the lightest control ----------
    pub bg0: Color32,
    pub bg1: Color32,
    pub bg2: Color32,
    pub bg3: Color32,
    pub bg4: Color32,
    /// A scope's fill outside its card colors (panels, wells of containers).
    pub scope_bg: Color32,
    pub well_bg: Color32,
    // -- Text, from brightest to dimmest ------------------------------------
    pub fg1: Color32,
    pub fg2: Color32,
    pub fg3: Color32,
    pub fg4: Color32,
    pub fg5: Color32,
    pub border1: Color32,
    pub border2: Color32,
    // -- State ---------------------------------------------------------------
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub info: Color32,
    pub ai: Color32,
    // -- Diff: low and high emphasis ----------------------------------------
    pub diff_add: Color32,
    pub diff_add_hi: Color32,
    pub diff_mod: Color32,
    pub diff_mod_hi: Color32,
    pub diff_del: Color32,
    pub diff_del_hi: Color32,
    pub diff_mov: Color32,
    pub diff_mov_hi: Color32,
    // -- Wires and trace -----------------------------------------------------
    pub wire_start: Color32,
    pub wire_end: Color32,
    pub wire_cycle_end: Color32,
    pub wire_dim: Color32,
    /// Where a wire off the selection ends: a little lighter than it starts.
    pub wire_dim_end: Color32,
    pub trace_gold: Color32,
    /// Ring around the focused scope, on the canvas and in the trace tray.
    pub focus: Color32,
    /// The relative-focus tint (the scope the trace is narrowed to).
    pub relative: Color32,
    /// The dashed outline of the relative-focus slot, and its text.
    pub relative_ring: Color32,
    pub relative_text: Color32,
    // -- Overlays (the trace tray's chrome); these carry their own alpha ------
    /// Fill of a pill button on an overlay.
    pub overlay_bg: Color32,
    /// Fill of a floating overlay: the canvas shows through a little.
    pub overlay_bg_strong: Color32,
    pub overlay_border: Color32,
    /// The surface an earlier step of the trail sits on: its outline and the
    /// lines of its hatch.
    pub trace_surface_border: Color32,
    pub trace_surface_hatch: Color32,
    // -- Syntax ---------------------------------------------------------------
    pub syn_type: Color32,
    pub syn_comment: Color32,
    pub syn_doc: Color32,
    pub syn_keyword: Color32,
    pub syn_self: Color32,
    pub syn_field: Color32,
    pub syn_macro: Color32,
    pub syn_param: Color32,
    pub syn_number: Color32,
    pub syn_lifetime: Color32,
    /// Strings: the design lists no color for them, so a warm one that does
    /// not collide with the field orange.
    pub syn_string: Color32,
    // -- Hulls (the eight walkthrough group colors) ---------------------------
    pub hulls: [Color32; 8],
}

/// The shared token set, built on first use.
pub fn tokens() -> &'static Tokens {
    static TOKENS: OnceLock<Tokens> = OnceLock::new();
    TOKENS.get_or_init(Tokens::new)
}

impl Tokens {
    fn new() -> Self {
        Self {
            bg0: oklch(0.15, 0.0021, 286.0),
            bg1: oklch(0.195, 0.0, 239.0),
            bg2: oklch(0.1921, 0.004, 286.0),
            bg3: oklch(0.2191, 0.0058, 286.0),
            bg4: oklch(0.2578, 0.0074, 286.0),
            scope_bg: oklch(0.173, 0.0, 0.0),
            well_bg: oklch(0.2308, 0.0, 0.0),
            fg1: oklch(0.97, 0.0, 0.0),
            fg2: oklch(0.90, 0.0, 0.0),
            fg3: oklch(0.72, 0.0, 0.0),
            fg4: oklch(0.56, 0.0, 0.0),
            fg5: oklch(0.42, 0.0, 0.0),
            border1: oklch(0.385, 0.0, 0.0),
            border2: oklch(0.4495, 0.0, 0.0),
            success: oklch(0.72, 0.16, 145.0),
            warning: oklch(0.78, 0.16, 75.0),
            danger: oklch(0.70, 0.20, 28.0),
            info: oklch(0.72, 0.14, 220.0),
            ai: oklch(0.70, 0.17, 295.0),
            diff_add: oklch(0.64, 0.17, 145.0),
            diff_add_hi: oklch(0.72, 0.19, 145.0),
            diff_mod: oklch(0.62, 0.15, 95.0),
            diff_mod_hi: oklch(0.70, 0.17, 95.0),
            diff_del: oklch(0.62, 0.18, 28.0),
            diff_del_hi: oklch(0.70, 0.20, 28.0),
            diff_mov: oklch(0.64, 0.15, 245.0),
            diff_mov_hi: oklch(0.72, 0.17, 245.0),
            wire_start: oklch(0.623, 0.188, 259.8),
            wire_end: oklch(0.623, 0.189, 300.0),
            wire_cycle_end: oklch(0.66, 0.2, 28.0),
            wire_dim: oklch(0.46, 0.012, 262.0),
            wire_dim_end: oklch(0.52, 0.012, 262.0),
            trace_gold: oklch(0.7952, 0.1617, 86.05),
            focus: oklch(0.78, 0.15, 220.0),
            relative: oklch(0.72, 0.12, 182.5),
            relative_ring: oklch(0.76, 0.12, 182.5),
            relative_text: oklch(0.84, 0.1, 182.5),
            overlay_bg: css_alpha(oklch(0.1785, 0.0041, 285.98), 158),
            overlay_bg_strong: css_alpha(oklch(0.1553, 0.0042, 285.9), 199),
            overlay_border: css_alpha(Color32::WHITE, 26),
            trace_surface_border: css_alpha(oklch(0.80, 0.025, 250.0), 128),
            trace_surface_hatch: css_alpha(oklch(0.86, 0.02, 250.0), 31),
            syn_type: oklch(0.828, 0.189, 84.4),
            syn_comment: oklch(0.792, 0.209, 151.7),
            syn_doc: oklch(0.871, 0.15, 154.4),
            syn_keyword: oklch(0.714, 0.203, 305.5),
            syn_self: oklch(0.74, 0.238, 322.2),
            syn_field: oklch(0.75, 0.183, 55.9),
            syn_macro: oklch(0.828, 0.111, 230.3),
            syn_param: oklch(0.78, 0.16, 75.0),
            syn_number: oklch(0.72, 0.0, 0.0),
            syn_lifetime: oklch(0.777, 0.152, 181.9),
            syn_string: oklch(0.83, 0.1, 40.0),
            // gold, blue, teal, purple are the checked values; the rest are
            // placed on the hue wheel between them.
            hulls: [
                oklch(0.7952, 0.1617, 86.05),
                oklch(0.6231, 0.188, 259.81),
                oklch(0.7038, 0.123, 182.5),
                oklch(0.6268, 0.2325, 303.9),
                oklch(0.70, 0.19, 50.0),
                oklch(0.68, 0.21, 350.0),
                oklch(0.72, 0.19, 150.0),
                oklch(0.64, 0.22, 25.0),
            ],
        }
    }
}

/// Measures of one detail level, in pixels at zoom 1 before the level `scale`.
/// The scale keeps borders, titles and diff dots legible when a level draws
/// the map small (`--ep-geometry-scale-*`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LevelGeometry {
    /// `1`, `0.3`, `0.15` or `0.07`: Code, Module, Package, Architecture.
    pub scale: f32,
    /// Outline of a scope.
    pub scope_border: f32,
    /// The side stripe of a function, method, constructor and impl.
    pub stripe: f32,
    /// The side stripe of a field and a variant.
    pub field_stripe: f32,
    /// The dot that marks a changed scope.
    pub diff_dot: f32,
    /// Padding between a card's border and its body.
    pub inset: f32,
    /// The name in the title of a scope card (the design's Module card
    /// names its scope at 30 px beside a 48 px icon; the directory titles of
    /// Package and Architecture are 84 and 168 px).
    pub scope_title: f32,
    /// The name in the title of a file.
    pub file_title: f32,
}

impl LevelGeometry {
    pub const CODE: Self = Self {
        scale: 1.0,
        scope_border: 1.0,
        stripe: 4.0,
        field_stripe: 6.0,
        diff_dot: 10.0,
        inset: 8.0,
        scope_title: 12.5,
        file_title: 12.0,
    };
    pub const MODULE: Self = Self {
        scale: 0.3,
        scope_border: 4.0,
        stripe: 12.0,
        field_stripe: 14.0,
        diff_dot: 28.0,
        inset: 8.0,
        scope_title: 30.0,
        file_title: 36.0,
    };
    pub const PACKAGE: Self = Self {
        scale: 0.15,
        scope_border: 8.0,
        stripe: 16.0,
        field_stripe: 18.0,
        diff_dot: 56.0,
        inset: 8.0,
        scope_title: 84.0,
        file_title: 64.0,
    };
    pub const ARCHITECTURE: Self = Self {
        scale: 0.07,
        scope_border: 8.0,
        stripe: 16.0,
        field_stripe: 18.0,
        diff_dot: 112.0,
        inset: 8.0,
        scope_title: 168.0,
        file_title: 84.0,
    };

    /// The geometry of a canvas level.
    pub fn for_mode(mode: CanvasMode) -> Self {
        match mode {
            CanvasMode::Code => Self::CODE,
            CanvasMode::Module => Self::MODULE,
            CanvasMode::Package => Self::PACKAGE,
            CanvasMode::Architecture => Self::ARCHITECTURE,
        }
    }

    /// A length of the design in screen pixels for a level drawn at `zoom`:
    /// the value times the level's scale (1 at Code) times the camera zoom.
    pub fn px(self, world: f32, zoom: f32) -> f32 {
        world * self.scale * zoom
    }

    /// The size of a scope card's name on the screen at `zoom`, never under
    /// `floor`: the low-detail titles are large in the design and small on
    /// the map, so they stay readable.
    pub fn scope_title_px(self, zoom: f32, floor: f32) -> f32 {
        self.px(self.scope_title, zoom).max(floor)
    }

    /// The size of a file's name on the screen at `zoom`, never under `floor`.
    pub fn file_title_px(self, zoom: f32, floor: f32) -> f32 {
        self.px(self.file_title, zoom).max(floor)
    }
}

/// Narrowest a scope card is drawn, in world pixels.
pub const MIN_SCOPE_WIDTH: f32 = 240.0;
/// The folded corner of a file card.
pub const FILE_FOLD: f32 = 21.0;
/// Stroke of a wire, normal and in a dense map.
pub const WIRE_WIDTH: f32 = 2.0;
pub const WIRE_WIDTH_DENSE: f32 = 1.5;
/// Ring around a focused scope: width and gap.
pub const FOCUS_RING_WIDTH: f32 = 2.0;
pub const FOCUS_RING_GAP: f32 = 2.0;
/// The frame of the exploration in the trace tray: the alpha of its outline
/// (on `focus`) and of its fill (on `info`), out of 255.
pub const EXPLORATION_BORDER_ALPHA: u8 = 153;
pub const EXPLORATION_FILL_ALPHA: u8 = 26;
/// The relative-focus slot: the alpha of its wash and of its dashed border.
pub const RELATIVE_WASH_ALPHA: u8 = 20;
pub const RELATIVE_BORDER_ALPHA: u8 = 140;
/// Hatching of a constructor: stroke, period, alpha out of 255.
pub const HATCH_STROKE: f32 = 3.0;
pub const HATCH_PERIOD: f32 = 10.0;
pub const HATCH_ALPHA: u8 = 36;

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(color: Color32) -> String {
        format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
    }

    #[test]
    fn title_sizes_are_the_designs_times_the_level_scale_with_a_floor() {
        let world = |mode: CanvasMode| {
            let g = LevelGeometry::for_mode(mode);
            (g.px(g.scope_title, 1.0), g.px(g.file_title, 1.0))
        };
        let close =
            |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
        assert!(close(world(CanvasMode::Code), (12.5, 12.0)));
        assert!(
            close(world(CanvasMode::Module), (9.0, 10.8)),
            "30 and 36 at 0.3"
        );
        assert!(
            close(world(CanvasMode::Package), (12.6, 9.6)),
            "84 and 64 at 0.15"
        );
        assert!(
            close(world(CanvasMode::Architecture), (11.76, 5.88)),
            "168 and 84 at 0.07"
        );
        // Drawn small, a title stops at the floor.
        let module = LevelGeometry::MODULE;
        assert_eq!(module.scope_title_px(0.3, 9.0), 9.0);
        assert_eq!(module.file_title_px(0.65, 9.0), 9.0);
        assert!((module.file_title_px(1.0, 9.0) - 10.8).abs() < 1e-3);
        assert!((LevelGeometry::CODE.scope_title_px(0.9, 9.0) - 11.25).abs() < 1e-3);
    }

    #[test]
    fn the_wire_and_trace_tokens_are_the_replays_colors() {
        let t = tokens();
        assert_eq!(hex(t.wire_start), "#3b82f6");
        assert_eq!(hex(t.wire_end), "#9a65e6");
        assert_eq!(hex(t.trace_gold), "#eab308");
    }

    #[test]
    fn surfaces_get_lighter_from_bg0_to_bg4() {
        let t = tokens();
        let luma = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        let order = [t.bg0, t.bg2, t.bg3, t.bg4];
        assert!(
            order.windows(2).all(|w| luma(w[0]) < luma(w[1])),
            "{order:?}"
        );
        let text = [t.fg5, t.fg4, t.fg3, t.fg2, t.fg1];
        assert!(text.windows(2).all(|w| luma(w[0]) < luma(w[1])), "{text:?}");
    }

    #[test]
    fn level_geometry_follows_the_scale_table() {
        assert_eq!(LevelGeometry::for_mode(CanvasMode::Code).scale, 1.0);
        assert_eq!(LevelGeometry::for_mode(CanvasMode::Module).scale, 0.3);
        assert_eq!(
            LevelGeometry::for_mode(CanvasMode::Package).scope_border,
            8.0
        );
        assert_eq!(
            LevelGeometry::for_mode(CanvasMode::Architecture).diff_dot,
            112.0
        );
        // A length is the value times the level's scale and the camera zoom.
        assert_eq!(LevelGeometry::MODULE.px(4.0, 0.5), 4.0 * 0.3 * 0.5);
        assert_eq!(LevelGeometry::CODE.px(4.0, 0.5), 2.0);
    }

    #[test]
    fn hulls_are_eight_different_colors() {
        let hulls: std::collections::HashSet<_> = tokens().hulls.iter().copied().collect();
        assert_eq!(hulls.len(), 8);
    }
}
