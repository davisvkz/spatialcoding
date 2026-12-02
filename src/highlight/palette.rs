//! What a highlighted span is, and the color each canvas mode gives it.
//!
//! The highlighters class every span once and the cache keeps the classes,
//! so the color is chosen when the span is painted: the Classic canvas uses
//! GitHub Dark as Code Canvas does, the semantic levels and the trace tray
//! use the Etchpad's palette, and changing the mode highlights nothing again.

use std::sync::OnceLock;

use egui::Color32;

/// What a span of code is, for coloring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenClass {
    Text,
    Keyword,
    /// A function or method name.
    Function,
    /// A type, a constructor and a path segment.
    Type,
    Constant,
    Field,
    Macro,
    /// `self` and the other builtin variables.
    SelfValue,
    Number,
    Lifetime,
    String,
    Comment,
}

impl TokenClass {
    pub const ALL: [TokenClass; 12] = [
        TokenClass::Text,
        TokenClass::Keyword,
        TokenClass::Function,
        TokenClass::Type,
        TokenClass::Constant,
        TokenClass::Field,
        TokenClass::Macro,
        TokenClass::SelfValue,
        TokenClass::Number,
        TokenClass::Lifetime,
        TokenClass::String,
        TokenClass::Comment,
    ];
}

/// How a span is colored: by its class, or with the color the fallback
/// highlighter (syntect) already gave it, which no palette changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Class(TokenClass),
    Fixed(Color32),
}

/// One line of a highlighted file: its spans in order, the last ending with
/// the line break.
pub type HighlightedLine = Vec<(Paint, String)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxPalette {
    /// The design's palette (`ui::tokens`): the levels and the trace tray.
    Etchpad,
    /// What v2 Code Canvas paints code with: the Classic canvas.
    GithubDark,
}

impl SyntaxPalette {
    pub fn color(self, paint: Paint) -> Color32 {
        match paint {
            Paint::Fixed(color) => color,
            Paint::Class(class) => self.class_color(class),
        }
    }

    pub fn class_color(self, class: TokenClass) -> Color32 {
        match self {
            SyntaxPalette::GithubDark => github_dark(class),
            SyntaxPalette::Etchpad => {
                // Worked out once: the tokens are OKLCH and a frame asks for
                // a color per span.
                static COLORS: OnceLock<[Color32; 12]> = OnceLock::new();
                COLORS.get_or_init(|| TokenClass::ALL.map(etchpad))[class as usize]
            }
        }
    }
}

fn etchpad(class: TokenClass) -> Color32 {
    let t = crate::ui::tokens::tokens();
    match class {
        TokenClass::Text => t.fg2,
        TokenClass::Keyword => t.syn_keyword,
        TokenClass::Function => crate::canvas::scope_palette::scope_palette(crate::model::Hue::Method).text,
        TokenClass::Type | TokenClass::Constant => t.syn_type,
        TokenClass::Field => t.syn_field,
        TokenClass::Macro => t.syn_macro,
        TokenClass::SelfValue => t.syn_self,
        TokenClass::Number => t.syn_number,
        TokenClass::Lifetime => t.syn_lifetime,
        TokenClass::String => t.syn_string,
        TokenClass::Comment => t.syn_comment,
    }
}

/// GitHub Dark as decision-40 maps it: keywords, names of functions and
/// types, constants and properties, strings and comments. The text color is
/// the one measured on the reference captures.
fn github_dark(class: TokenClass) -> Color32 {
    let rgb = match class {
        TokenClass::Text => 0xc9d1d9,
        TokenClass::Keyword | TokenClass::SelfValue => 0xff7b72,
        TokenClass::Function | TokenClass::Type | TokenClass::Macro => 0xd2a8ff,
        TokenClass::Constant | TokenClass::Field | TokenClass::Number | TokenClass::Lifetime => 0x79c0ff,
        TokenClass::String => 0xa5d6ff,
        TokenClass::Comment => 0x8b949e,
    };
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_etchpad_palette_is_the_design_tokens() {
        let t = crate::ui::tokens::tokens();
        let color = |class| SyntaxPalette::Etchpad.class_color(class);
        assert_eq!(color(TokenClass::Text), t.fg2);
        assert_eq!(color(TokenClass::Keyword), t.syn_keyword);
        assert_eq!(color(TokenClass::Comment), t.syn_comment);
        assert_eq!(color(TokenClass::String), t.syn_string);
        // A constant is painted as a type, as before it had a class.
        assert_eq!(color(TokenClass::Constant), color(TokenClass::Type));
        // Each class has the color of its own place in the table.
        for class in TokenClass::ALL {
            assert_eq!(color(class), etchpad(class), "{class:?}");
        }
    }

    #[test]
    fn the_github_dark_palette_is_the_reference() {
        let color = |class| SyntaxPalette::GithubDark.class_color(class);
        assert_eq!(color(TokenClass::Text), Color32::from_rgb(0xc9, 0xd1, 0xd9));
        assert_eq!(color(TokenClass::Keyword), Color32::from_rgb(0xff, 0x7b, 0x72));
        assert_eq!(color(TokenClass::Function), Color32::from_rgb(0xd2, 0xa8, 0xff));
        assert_eq!(color(TokenClass::Type), color(TokenClass::Function), "types are painted as functions");
        assert_eq!(color(TokenClass::Constant), Color32::from_rgb(0x79, 0xc0, 0xff));
        assert_eq!(color(TokenClass::Field), color(TokenClass::Constant));
        assert_eq!(color(TokenClass::String), Color32::from_rgb(0xa5, 0xd6, 0xff));
        assert_eq!(color(TokenClass::Comment), Color32::from_rgb(0x8b, 0x94, 0x9e));
    }

    #[test]
    fn a_fallback_color_is_the_same_in_both_palettes() {
        let fixed = Paint::Fixed(Color32::from_rgb(10, 20, 30));
        assert_eq!(SyntaxPalette::Etchpad.color(fixed), Color32::from_rgb(10, 20, 30));
        assert_eq!(SyntaxPalette::GithubDark.color(fixed), Color32::from_rgb(10, 20, 30));
        assert_ne!(
            SyntaxPalette::Etchpad.color(Paint::Class(TokenClass::Keyword)),
            SyntaxPalette::GithubDark.color(Paint::Class(TokenClass::Keyword)),
        );
    }
}
