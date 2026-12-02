//! The colors of a construct, from its hue.
//!
//! One recipe for every hue: the same lightness and chroma, only the hue angle
//! changes, so a struct, a trait and a method are told apart by color and have
//! the same weight. Files and directories have recipes of their own. The model
//! only says which [`Hue`] a construct is in (`model::Hue::degrees`); the
//! colors are decided here, in OKLCH, and converted to sRGB.

use egui::Color32;

use crate::model::Hue;

/// An OKLCH color as sRGB, clamped into the gamut. `l` is 0..1, `c` is about
/// 0..0.37 and `h` is in degrees.
pub fn oklch(l: f32, c: f32, h: f32) -> Color32 {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_35 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let r = 4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_93 * s3;
    let g = -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_4 * s3;
    let bl = -0.004_196_086 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3;
    let encode = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        let v = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
        (v * 255.0 + 0.5) as u8
    };
    Color32::from_rgb(encode(r), encode(g), encode(bl))
}

/// The folded corner of a file card: a neutral grey of its own.
pub fn file_fold() -> Color32 {
    oklch(0.387, 0.0, 0.0)
}

/// What a construct is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopePalette {
    /// The area code is shown on.
    pub well: Color32,
    /// The card's fill.
    pub bg: Color32,
    /// Strokes and icons.
    pub color: Color32,
    /// Names and labels.
    pub text: Color32,
    /// The card's outline and stripes.
    pub border: Color32,
}

pub fn scope_palette(hue: Hue) -> ScopePalette {
    match hue {
        Hue::File => ScopePalette {
            well: oklch(0.231, 0.0, 0.0),
            bg: oklch(0.235, 0.0, 0.0),
            color: oklch(0.836, 0.0, 0.0),
            text: oklch(0.836, 0.0, 0.0),
            border: oklch(0.425, 0.012, 0.0),
        },
        Hue::Directory => {
            let degrees = hue.degrees();
            ScopePalette {
                well: oklch(0.205, 0.004, degrees),
                bg: oklch(0.265, 0.02, degrees),
                color: oklch(0.7, 0.065, degrees),
                text: oklch(0.7, 0.065, degrees),
                border: oklch(0.7, 0.065, degrees),
            }
        }
        _ => {
            let degrees = hue.degrees();
            ScopePalette {
                well: oklch(0.23, 0.004, degrees),
                bg: oklch(0.30, 0.02, degrees),
                color: oklch(0.65, 0.11, degrees),
                text: oklch(0.716, 0.14, degrees),
                border: oklch(0.515, 0.11, degrees),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(color: Color32) -> String {
        format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
    }

    #[test]
    fn oklch_converts_to_the_srgb_the_replays_colors_are() {
        // The start of the Etchpad's wires: oklch(62.3% .188 259.8).
        assert_eq!(hex(oklch(0.623, 0.188, 259.8)), "#3b82f6");
        assert_eq!(hex(oklch(0.623, 0.189, 300.0)), "#9a65e6");
        // The trace gold.
        assert_eq!(hex(oklch(0.7952, 0.1617, 86.05)), "#eab308");
        assert_eq!(hex(oklch(0.0, 0.0, 0.0)), "#000000");
        assert_eq!(hex(oklch(1.0, 0.0, 0.0)), "#ffffff");
    }

    #[test]
    fn a_hue_gives_the_recipe_its_colors() {
        let method = scope_palette(Hue::Method);
        assert_eq!(hex(method.bg), "#282e38");
        assert_eq!(hex(method.border), "#4067a6");
        assert_eq!(hex(method.color), "#678fd2");
        assert_eq!(hex(method.text), "#6ea3fa");
        assert_eq!(hex(scope_palette(Hue::Trait).bg), "#332b34");
        assert_eq!(hex(scope_palette(Hue::Module).text), "#ee7d76");
    }

    #[test]
    fn files_and_directories_have_their_own_recipes() {
        let file = scope_palette(Hue::File);
        assert_eq!((file.color.r(), file.color.g(), file.color.b()), (0xc9, 0xc9, 0xc9));
        assert_eq!(hex(file.bg), "#1e1e1e");
        assert_eq!(hex(scope_palette(Hue::Directory).bg), "#29251a");
        // The fold is darker than the file's border.
        assert_eq!(hex(file_fold()), "#444444");
    }

    #[test]
    fn every_hue_is_a_different_color() {
        let hues = [
            Hue::Type, Hue::TypeAlias, Hue::Method, Hue::MethodAlt, Hue::Trait, Hue::Impl,
            Hue::Enum, Hue::Variant, Hue::Field, Hue::Module,
        ];
        let colors: std::collections::HashSet<_> =
            hues.iter().map(|hue| scope_palette(*hue).color).collect();
        assert_eq!(colors.len(), hues.len());
    }
}
