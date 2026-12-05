//! Highlighted spans use the same Etchpad palette at every detail level.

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
}

impl SyntaxPalette {
    pub fn color(self, paint: Paint) -> Color32 {
        match paint {
            Paint::Fixed(color) => color,
            Paint::Class(class) => self.class_color(class),
        }
    }

    pub fn class_color(self, class: TokenClass) -> Color32 {
        // Worked out once: the tokens are OKLCH and a frame asks for
        // a color per span.
        static COLORS: OnceLock<[Color32; 12]> = OnceLock::new();
        COLORS.get_or_init(|| TokenClass::ALL.map(etchpad))[class as usize]
    }
}

fn etchpad(class: TokenClass) -> Color32 {
    let t = crate::ui::tokens::tokens();
    match class {
        TokenClass::Text => t.fg2,
        TokenClass::Keyword => t.syn_keyword,
        TokenClass::Function => {
            crate::canvas::scope_palette::scope_palette(crate::model::Hue::Method).text
        }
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
    fn a_fallback_color_is_kept() {
        let fixed = Paint::Fixed(Color32::from_rgb(10, 20, 30));
        assert_eq!(
            SyntaxPalette::Etchpad.color(fixed),
            Color32::from_rgb(10, 20, 30)
        );
    }
}
