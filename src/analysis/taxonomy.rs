//! The taxonomy of the languages besides Rust: which syntax node is which
//! kind of construct, and how visible it is.
//!
//! Rust has its own reading in `scopes.rs` (impls, rows, numbered items).
//! TypeScript, JavaScript, Python and Go share one walk; what differs between
//! them is in the tables here: the node kinds that are declarations
//! ([`table`]), the ones that are imports, what a Go `type` is, and the rule
//! each language has for what is seen from outside ([`access`]).

use tree_sitter::Node;

use super::cst::CstLanguage;
use crate::model::{Access, ConstructKind};

/// One row of a language's table: a node kind of its grammar and the kind of
/// construct it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub node: &'static str,
    pub kind: ConstructKind,
}

const fn row(node: &'static str, kind: ConstructKind) -> Row {
    Row { node, kind }
}

use ConstructKind as K;

const TYPESCRIPT: &[Row] = &[
    row("class_declaration", K::Class),
    row("abstract_class_declaration", K::Class),
    row("interface_declaration", K::Interface),
    row("enum_declaration", K::Enum),
    row("type_alias_declaration", K::TypeAlias),
    row("internal_module", K::Module),
    row("function_declaration", K::Function),
    row("generator_function_declaration", K::Function),
    row("function_signature", K::Function),
    row("lexical_declaration", K::Function),
    row("variable_declaration", K::Function),
    row("method_definition", K::Method),
    row("method_signature", K::Method),
    row("public_field_definition", K::Field),
    row("property_signature", K::Field),
    row("enum_assignment", K::Variant),
    row("import_statement", K::Import),
];

const JAVASCRIPT: &[Row] = &[
    row("class_declaration", K::Class),
    row("function_declaration", K::Function),
    row("generator_function_declaration", K::Function),
    row("lexical_declaration", K::Function),
    row("variable_declaration", K::Function),
    row("method_definition", K::Method),
    row("field_definition", K::Field),
    row("import_statement", K::Import),
];

const PYTHON: &[Row] = &[
    row("class_definition", K::Class),
    row("function_definition", K::Function),
    row("import_statement", K::Import),
    row("import_from_statement", K::Import),
];

const GO: &[Row] = &[
    row("function_declaration", K::Function),
    row("method_declaration", K::Method),
    row("type_declaration", K::TypeAlias),
    row("field_declaration", K::Field),
    row("const_declaration", K::Const),
    row("var_declaration", K::Const),
    row("import_declaration", K::Import),
];

/// The declarations of `language`: each node kind that becomes a construct
/// and the kind it becomes. A binding (`lexical_declaration`) is a function
/// only when its value is one; a Python function inside a class is a method;
/// a Go `type` is a struct, an interface or an alias by what it names
/// ([`go_type_kind`]). Rust and Java are not in these tables.
pub fn table(language: CstLanguage) -> &'static [Row] {
    match language {
        CstLanguage::TypeScript | CstLanguage::Tsx => TYPESCRIPT,
        CstLanguage::JavaScript => JAVASCRIPT,
        CstLanguage::Python => PYTHON,
        CstLanguage::Go => GO,
        CstLanguage::Rust | CstLanguage::Java => &[],
    }
}

/// Whether a node kind is an import of `language`: a row without a name,
/// numbered under its parent (`import.1`), as Rust's `use`.
pub fn is_import(language: CstLanguage, kind: &str) -> bool {
    table(language).iter().any(|row| row.kind == K::Import && row.node == kind)
}

/// What a Go `type_declaration` declares, by the type its spec names.
pub fn go_type_kind(declaration: Node<'_>) -> ConstructKind {
    let spec = go_type_spec(declaration);
    match spec.and_then(|spec| spec.child_by_field_name("type")).map(|ty| ty.kind()) {
        Some("struct_type") => K::Struct,
        Some("interface_type") => K::Interface,
        _ => K::TypeAlias,
    }
}

/// The `type_spec` (or alias) of a Go `type_declaration` with one spec.
pub fn go_type_spec(declaration: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = declaration.walk();
    declaration.named_children(&mut cursor).find(|child| matches!(child.kind(), "type_spec" | "type_alias"))
}

/// How visible a construct of `language` is outside where it is declared.
///
/// - **TypeScript and JavaScript**: at the top of a file, what is exported is
///   public and the rest is private to the module; a member of a class is
///   private when it says `private` or `protected` or its name starts with
///   `#`, public otherwise; a member of an interface or an enum has no
///   visibility of its own.
/// - **Python**: a name that starts with one underscore is private by
///   convention, as is one with two that does not end with two (`__x`);
///   anything else is public (`__init__` too).
/// - **Go**: a name that starts with an upper-case letter is exported.
pub fn access(language: CstLanguage, node: Node<'_>, source: &str, name: &str) -> Access {
    match language {
        CstLanguage::TypeScript | CstLanguage::Tsx | CstLanguage::JavaScript => js_access(node, source, name),
        CstLanguage::Python => {
            let dunder = name.starts_with("__") && name.ends_with("__") && name.len() > 4;
            if name.starts_with('_') && !dunder { Access::Private } else { Access::Public }
        }
        CstLanguage::Go => match name.chars().next() {
            Some(first) if first.is_uppercase() => Access::Public,
            Some(_) => Access::Private,
            None => Access::Unknown,
        },
        CstLanguage::Rust | CstLanguage::Java => Access::Unknown,
    }
}

fn js_access(node: Node<'_>, source: &str, name: &str) -> Access {
    let parent = node.parent().map(|parent| parent.kind());
    match parent {
        Some("class_body") => {
            let mut cursor = node.walk();
            let modifier = node
                .children(&mut cursor)
                .find(|child| child.kind() == "accessibility_modifier")
                .and_then(|child| child.utf8_text(source.as_bytes()).ok());
            if name.starts_with('#') || matches!(modifier, Some("private" | "protected")) {
                Access::Private
            } else {
                Access::Public
            }
        }
        Some("interface_body" | "enum_body" | "object_type") => Access::Unknown,
        Some("export_statement") => Access::Public,
        // A declaration inside a namespace or a function is its container's business.
        Some("program") => Access::Private,
        // `namespace X { }` at the top of a file is a statement of the program.
        Some("expression_statement") if node.parent().and_then(|p| p.parent()).is_some_and(|p| p.kind() == "program") => Access::Private,
        _ => Access::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_names_a_node_kind_of_its_grammar() {
        for language in [CstLanguage::TypeScript, CstLanguage::Tsx, CstLanguage::JavaScript, CstLanguage::Python, CstLanguage::Go] {
            let grammar = language.grammar();
            let rows = table(language);
            assert!(!rows.is_empty(), "{}", language.name());
            for row in rows {
                assert_ne!(grammar.id_for_node_kind(row.node, true), 0, "{}: {} is not a node of the grammar", language.name(), row.node);
            }
            // A node kind is listed once.
            let mut nodes: Vec<&str> = rows.iter().map(|row| row.node).collect();
            nodes.sort_unstable();
            nodes.dedup();
            assert_eq!(nodes.len(), rows.len(), "{}", language.name());
            assert!(rows.iter().any(|row| row.kind == K::Import), "{} has imports", language.name());
        }
        assert!(table(CstLanguage::Rust).is_empty(), "Rust has its own reading");
        assert!(is_import(CstLanguage::Python, "import_from_statement") && !is_import(CstLanguage::Go, "import_statement"));
    }
}
