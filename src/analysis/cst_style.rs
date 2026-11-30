//! How the CST is tinted on the canvas (`codecanvas/renderizacao/cst.md`):
//! the role families and their colors (`DEFAULT_CST` of the reference), the
//! the per-language role tables with their default-visible flag, and the
//! per-type style (fill, border).

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::cst::CstLanguage;

/// The families of the reference's `DEFAULT_CST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Function,
    Class,
    Variable,
    Conditional,
    Loop,
    Switch,
    ErrorHandling,
    Return,
    Call,
    Member,
    Expression,
    Jsx,
    Import,
    Export,
    Default,
}

impl Family {
    /// The name of the role, as the reference's table calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Class => "class",
            Self::Variable => "variable",
            Self::Conditional => "conditional",
            Self::Loop => "loop",
            Self::Switch => "switch",
            Self::ErrorHandling => "errorHandling",
            Self::Return => "return",
            Self::Call => "call",
            Self::Member => "member",
            Self::Expression => "expression",
            Self::Jsx => "jsx",
            Self::Import => "import",
            Self::Export => "export",
            Self::Default => "default",
        }
    }

    pub fn color(self) -> [u8; 3] {
        let hex: u32 = match self {
            Self::Function => 0x3B82F6,
            Self::Class => 0xA855F7,
            Self::Variable => 0x22C55E,
            Self::Conditional => 0xF97316,
            Self::Loop => 0xEC4899,
            Self::Switch => 0xEAB308,
            Self::ErrorHandling => 0xEF4444,
            Self::Return => 0x06B6D4,
            Self::Call => 0x0EA5E9,
            Self::Member => 0x6366F1,
            Self::Expression => 0x9CA3AF,
            Self::Jsx => 0x22D3EE,
            Self::Import => 0xFB923C,
            Self::Export => 0xA3E635,
            Self::Default => 0x94A3B8,
        };
        [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
    }
}

/// The family of a grammar node kind (tree-sitter kinds of every bundled
/// grammar). The kinds named one by one come before the ones told by a part
/// of their name, so `method_invocation` is a call and not a function, and
/// `type_switch_statement` a switch and not a type.
pub fn family_of(kind: &str) -> Family {
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| kind.starts_with(p));
    if kind.contains("import") || matches!(kind, "use_declaration" | "package_clause" | "package_declaration") {
        Family::Import
    } else if kind.contains("export") {
        Family::Export
    } else if kind.starts_with("jsx_") {
        Family::Jsx
    } else if matches!(
        kind,
        "try_statement" | "catch_clause" | "finally_clause" | "throw_statement" | "try_expression" | "except_clause"
            | "try_with_resources_statement" | "raise_statement"
    ) {
        Family::ErrorHandling
    } else if matches!(
        kind,
        "for_statement" | "for_in_statement" | "while_statement" | "do_statement" | "loop_expression"
            | "for_expression" | "while_expression" | "enhanced_for_statement"
    ) {
        Family::Loop
    } else if matches!(
        kind,
        "switch_statement" | "switch_body" | "switch_case" | "match_expression" | "expression_switch_statement"
            | "type_switch_statement" | "select_statement" | "match_statement" | "switch_expression" | "switch_block"
    ) {
        Family::Switch
    } else if matches!(kind, "if_statement" | "if_expression" | "else_clause" | "elif_clause" | "ternary_expression") {
        Family::Conditional
    } else if kind == "return_statement" || kind == "return_expression" {
        Family::Return
    } else if matches!(kind, "call_expression" | "new_expression" | "macro_invocation" | "call" | "method_invocation" | "object_creation_expression") {
        Family::Call
    } else if matches!(kind, "member_expression" | "field_expression" | "subscript_expression" | "attribute" | "field_access" | "selector_expression") {
        Family::Member
    } else if kind.contains("function") || kind.contains("method") || kind == "closure_expression" {
        Family::Function
    } else if starts(&["class", "interface", "struct", "trait", "type_", "enum", "impl_", "mod_", "decorated_", "abstract_"]) {
        Family::Class
    } else if kind.contains("declaration")
        || kind.contains("assignment")
        || matches!(kind, "const_item" | "static_item" | "property_signature" | "public_field_definition")
    {
        Family::Variable
    } else if matches!(kind, "expression_statement" | "binary_expression" | "unary_expression" | "parenthesized_expression") {
        Family::Expression
    } else {
        Family::Default
    }
}

/// The kinds of a language that are not shown by default: its conditionals
/// and its switches, which the reference draws with a left border only. The
/// reference hides `if_statement`, `else_clause` and `switch_statement`; each
/// language lists what it calls those.
pub fn hidden_kinds(language: CstLanguage) -> &'static [&'static str] {
    match language {
        CstLanguage::Rust => &["if_expression", "else_clause", "match_expression"],
        CstLanguage::TypeScript | CstLanguage::Tsx | CstLanguage::JavaScript => &["if_statement", "else_clause", "switch_statement"],
        CstLanguage::Python => &["if_statement", "elif_clause", "else_clause", "match_statement"],
        CstLanguage::Go => &["if_statement", "expression_switch_statement", "type_switch_statement"],
        CstLanguage::Java => &["if_statement", "switch_expression"],
    }
}

/// One row of a language's role table: a role, whether it is shown by
/// default, and the node kinds of the grammar that have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Role {
    pub family: Family,
    pub default_visible: bool,
    /// Sorted.
    pub kinds: Vec<String>,
}

/// The role table of a language: every named node kind of its grammar, under
/// its role, with the flag that says whether the Symbol Mapping and the tint
/// show it before the user changes anything. A family has two rows when some
/// of its kinds are hidden (`conditional`: `if_statement` is, a ternary is
/// not). The table is built once from the grammar itself, so a kind the
/// grammar gains is in it.
pub fn roles(language: CstLanguage) -> &'static [Role] {
    static TABLES: OnceLock<Vec<Vec<Role>>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| CstLanguage::ALL.iter().map(|language| build_roles(*language)).collect());
    let at = CstLanguage::ALL.iter().position(|known| *known == language).unwrap_or(0);
    &tables[at]
}

fn build_roles(language: CstLanguage) -> Vec<Role> {
    let grammar = language.grammar();
    let hidden = hidden_kinds(language);
    let mut roles: Vec<Role> = Vec::new();
    for id in 0..grammar.node_kind_count() as u16 {
        if !grammar.node_kind_is_named(id) || !grammar.node_kind_is_visible(id) {
            continue;
        }
        let Some(kind) = grammar.node_kind_for_id(id) else { continue };
        let (family, default_visible) = (family_of(kind), !hidden.contains(&kind));
        match roles.iter_mut().find(|role| role.family == family && role.default_visible == default_visible) {
            Some(role) if !role.kinds.iter().any(|known| known == kind) => role.kinds.push(kind.to_owned()),
            Some(_) => {}
            None => roles.push(Role { family, default_visible, kinds: vec![kind.to_owned()] }),
        }
    }
    for role in &mut roles {
        role.kinds.sort_unstable();
    }
    roles.sort_by_key(|role| (role.family.name(), !role.default_visible));
    roles
}

/// The row of `language`'s table that `kind` is in.
pub fn role_of(language: CstLanguage, kind: &str) -> Option<&'static Role> {
    roles(language).iter().find(|role| role.kinds.binary_search_by(|known| known.as_str().cmp(kind)).is_ok())
}

/// Whether `kind` is shown by default in `language`. A kind the grammar does
/// not have is shown.
pub fn default_visible(language: CstLanguage, kind: &str) -> bool {
    role_of(language, kind).is_none_or(|role| role.default_visible)
}

/// Whether a kind is hidden by default, whatever the language: the styles
/// are kept by kind, and a kind two grammars share has the same flag in both
/// (a test holds the tables to that).
pub fn hidden_by_default(kind: &str) -> bool {
    CstLanguage::ALL.iter().any(|language| hidden_kinds(*language).contains(&kind))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FillMode {
    #[default]
    Solid,
    Gradient,
}

/// Which sides of the tint rectangle get the border.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sides {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

impl Sides {
    pub const ALL: Self = Self { top: true, right: true, bottom: true, left: true };
    pub const LEFT_ONLY: Self = Self { top: false, right: false, bottom: false, left: true };
}

/// The style of one node kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CstTypeStyle {
    pub visible: bool,
    pub fill: FillMode,
    pub color: [u8; 3],
    /// End color of a gradient fill.
    pub color_end: [u8; 3],
    /// Fill alpha, 0–1, on top of the level's base alpha (4 % in the editor).
    pub fill_alpha: f32,
    pub border_color: [u8; 3],
    /// Width in screen px at zoom 1; divided by the zoom when drawn (0.5).
    pub border_width: f32,
    pub border_alpha: f32,
    pub sides: Sides,
}

impl Default for CstTypeStyle {
    fn default() -> Self {
        let color = Family::Default.color();
        Self {
            visible: true,
            fill: FillMode::Solid,
            color,
            color_end: color,
            fill_alpha: 1.0,
            border_color: color,
            border_width: 0.5,
            border_alpha: 0.5,
            sides: Sides::ALL,
        }
    }
}

impl CstTypeStyle {
    /// The reference's default for `kind`: its family color, and for the
    /// hidden kinds only a left border.
    pub fn default_for(kind: &str) -> Self {
        let color = family_of(kind).color();
        let hidden = hidden_by_default(kind);
        Self {
            visible: !hidden,
            color,
            color_end: color,
            border_color: color,
            fill_alpha: if hidden { 0.0 } else { 1.0 },
            sides: if hidden { Sides::LEFT_ONLY } else { Sides::ALL },
            ..Default::default()
        }
    }

    /// Stroke alpha: `min(2 · fill alpha, 1)` for a node with a fill (the
    /// fill alpha being the level's base alpha times the type's); a node
    /// without one (the hidden kinds) uses the border alpha.
    pub fn stroke_alpha(&self, fill_alpha: f32) -> f32 {
        if fill_alpha > 0.0 {
            (fill_alpha * 2.0).min(1.0)
        } else {
            self.border_alpha.clamp(0.0, 1.0)
        }
    }

    /// Border width on screen at `zoom` (the stored width is divided by it,
    /// so the line keeps its size in world space).
    pub fn border_px(&self, zoom: f32) -> f32 {
        self.border_width / zoom.max(1e-4)
    }
}

/// Opacity of the tint of a node under a hovered one: by nesting level
/// `[1, .5, .25, .12]`, the last for every deeper level.
pub fn hover_nesting_opacity(level: usize) -> f32 {
    [1.0, 0.5, 0.25, 0.12][level.min(3)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_have_the_reference_colors() {
        let hex = |f: Family| {
            let [r, g, b] = f.color();
            format!("{r:02X}{g:02X}{b:02X}")
        };
        let expected = [
            (Family::Function, "3B82F6"),
            (Family::Class, "A855F7"),
            (Family::Variable, "22C55E"),
            (Family::Conditional, "F97316"),
            (Family::Loop, "EC4899"),
            (Family::Switch, "EAB308"),
            (Family::ErrorHandling, "EF4444"),
            (Family::Return, "06B6D4"),
            (Family::Call, "0EA5E9"),
            (Family::Member, "6366F1"),
            (Family::Expression, "9CA3AF"),
            (Family::Jsx, "22D3EE"),
            (Family::Import, "FB923C"),
            (Family::Export, "A3E635"),
            (Family::Default, "94A3B8"),
        ];
        for (family, color) in expected {
            assert_eq!(hex(family), color, "{family:?}");
        }
    }

    #[test]
    fn kinds_of_every_grammar_land_in_their_family() {
        let cases = [
            ("function_item", Family::Function),
            ("arrow_function", Family::Function),
            ("class_declaration", Family::Class),
            ("struct_item", Family::Class),
            ("type_alias_declaration", Family::Class),
            ("lexical_declaration", Family::Variable),
            ("if_statement", Family::Conditional),
            ("for_statement", Family::Loop),
            ("switch_statement", Family::Switch),
            ("match_expression", Family::Switch),
            ("try_statement", Family::ErrorHandling),
            ("throw_statement", Family::ErrorHandling),
            ("return_statement", Family::Return),
            ("call_expression", Family::Call),
            ("member_expression", Family::Member),
            ("expression_statement", Family::Expression),
            ("jsx_element", Family::Jsx),
            ("import_statement", Family::Import),
            ("use_declaration", Family::Import),
            ("export_statement", Family::Export),
            ("identifier", Family::Default),
        ];
        for (kind, family) in cases {
            assert_eq!(family_of(kind), family, "{kind}");
        }
    }

    #[test]
    fn every_language_has_a_role_table_that_covers_its_grammar_and_decides_the_defaults() {
        for language in CstLanguage::ALL {
            let table = roles(language);
            assert!(table.len() >= 8, "{}: {} roles", language.name(), table.len());
            // Every kind is in one row only.
            let mut seen = std::collections::HashSet::new();
            for role in table {
                assert!(!role.kinds.is_empty());
                for kind in &role.kinds {
                    assert!(seen.insert(kind.as_str()), "{}: {kind} is in two roles", language.name());
                    // The row is what the style of the kind starts from.
                    assert_eq!(role_of(language, kind), Some(role));
                    assert_eq!(default_visible(language, kind), role.default_visible);
                    assert_eq!(CstTypeStyle::default_for(kind).visible, role.default_visible, "{}: {kind}", language.name());
                    assert_eq!(family_of(kind), role.family);
                }
            }
            // What is hidden is listed for the language, exists in its
            // grammar, and is a conditional or a switch.
            let hidden: Vec<&str> = table.iter().filter(|role| !role.default_visible).flat_map(|role| role.kinds.iter().map(String::as_str)).collect();
            let mut listed = hidden_kinds(language).to_vec();
            listed.sort_unstable();
            let mut found = hidden.clone();
            found.sort_unstable();
            assert_eq!(found, listed, "{}", language.name());
            assert!(table.iter().filter(|role| !role.default_visible).all(|role| matches!(role.family, Family::Conditional | Family::Switch)));
            // The functions and the classes of every language are shown.
            for family in [Family::Function, Family::Class] {
                assert!(table.iter().any(|role| role.family == family && role.default_visible), "{}: {family:?}", language.name());
            }
        }
        // The same kind is not shown in one grammar and hidden in another.
        for kind in CstLanguage::ALL.iter().flat_map(|language| hidden_kinds(*language)) {
            for language in CstLanguage::ALL {
                assert!(role_of(language, kind).is_none_or(|role| !role.default_visible), "{kind} in {}", language.name());
            }
        }
        // A ternary is a conditional that is shown; a kind no grammar has is shown.
        assert!(default_visible(CstLanguage::TypeScript, "ternary_expression"));
        assert!(default_visible(CstLanguage::Rust, "no_such_kind"));
        assert_eq!(Family::ErrorHandling.name(), "errorHandling");
    }

    #[test]
    fn java_kinds_land_in_their_roles() {
        let cases = [
            ("method_declaration", Family::Function),
            ("class_declaration", Family::Class),
            ("import_declaration", Family::Import),
            ("package_declaration", Family::Import),
            ("enhanced_for_statement", Family::Loop),
            ("try_with_resources_statement", Family::ErrorHandling),
            ("method_invocation", Family::Call),
            ("field_access", Family::Member),
            ("local_variable_declaration", Family::Variable),
            ("switch_expression", Family::Switch),
        ];
        for (kind, family) in cases {
            let role = role_of(CstLanguage::Java, kind).unwrap_or_else(|| panic!("{kind} is not a kind of the Java grammar"));
            assert_eq!(role.family, family, "{kind}");
        }
        assert!(!default_visible(CstLanguage::Java, "if_statement"));
        assert!(!default_visible(CstLanguage::Java, "switch_expression"));
        assert!(default_visible(CstLanguage::Java, "method_declaration"));
    }

    #[test]
    fn if_else_and_switch_are_hidden_with_only_a_left_border() {
        for kind in ["if_statement", "else_clause", "switch_statement"] {
            let style = CstTypeStyle::default_for(kind);
            assert!(!style.visible && style.fill_alpha == 0.0, "{kind}");
            assert_eq!(style.sides, Sides::LEFT_ONLY);
        }
        let shown = CstTypeStyle::default_for("function_item");
        assert!(shown.visible);
        assert_eq!(shown.sides, Sides::ALL);
        assert_eq!(shown.border_width, 0.5);
    }

    #[test]
    fn stroke_alpha_doubles_up_to_one_and_border_width_divides_by_zoom() {
        let style = CstTypeStyle::default();
        assert!((style.stroke_alpha(0.04) - 0.08).abs() < 1e-6);
        assert!((style.stroke_alpha(0.10) - 0.20).abs() < 1e-6);
        assert_eq!(style.stroke_alpha(0.9), 1.0, "capped at 1");
        assert_eq!(CstTypeStyle::default_for("if_statement").stroke_alpha(0.0), 0.5);
        assert_eq!(style.border_px(0.25), 2.0);
    }

    #[test]
    fn hover_opacity_falls_by_nesting() {
        assert_eq!([0, 1, 2, 3, 9].map(hover_nesting_opacity), [1.0, 0.5, 0.25, 0.12, 0.12]);
    }
}
