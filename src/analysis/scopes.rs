//! The scopes of a source file: its declarations, and the constructs the
//! model builds from them.
//!
//! Two consumers read the same syntax trees with the same eyes. The semantic
//! canvas draws a tile for each declaration (`canvas/semantic.rs`); the model
//! gives each one an identity ([`extract`]). The classification of a node as a
//! declaration lives here, once, so what is drawn and what is named cannot
//! drift apart.

use std::collections::HashMap;
use std::path::Path;

use tree_sitter::Node;

use super::cst::{CstLanguage, parse_tree};
use super::taxonomy;
use super::dependencies::LineSpan;
use crate::model::{Access, Construct, ConstructKey, ConstructKind, Hue, ScopeVariant, Segment};

/// Declarations read per file; a generated file would otherwise build tens of
/// thousands.
pub(crate) const MAX_BLOCKS: usize = 8_000;
/// Nesting followed in one file.
pub(crate) const MAX_DEPTH: usize = 64;

// ---------------------------------------------------------------------------
// Classification shared with the semantic canvas
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockKind {
    Type,
    Callable,
    Value,
    Statement,
}

pub(crate) fn binding(node: Node<'_>) -> Option<Node<'_>> {
    let first = node.named_child(0)?;
    (node.named_child_count() == 1 && first.kind() == "variable_declarator").then_some(first)
}

pub(crate) fn name_node(node: Node<'_>) -> Option<Node<'_>> {
    let name = match node.kind() {
        "impl_item" => node.child_by_field_name("type"),
        "lexical_declaration" | "variable_declaration" => {
            binding(node)?.child_by_field_name("name")
        }
        // A JavaScript class field calls its name `property`.
        "field_definition" => node.child_by_field_name("property").or_else(|| node.child_by_field_name("name")),
        _ => node.child_by_field_name("name"),
    }?;
    Some(name)
}

pub(crate) fn callable_initializer(node: Node<'_>) -> Option<Node<'_>> {
    binding(node)?.child_by_field_name("value").filter(|n| {
        matches!(
            n.kind(),
            "arrow_function" | "function_expression" | "generator_function"
        )
    })
}

/// What a declaration node is, and the word for it. `None` for anything else.
pub(crate) fn declaration(node: Node<'_>) -> Option<(BlockKind, &'static str)> {
    use BlockKind::*;
    Some(match node.kind() {
        "class_declaration" | "abstract_class_declaration" | "class_definition" => (Type, "class"),
        "struct_item" => (Type, "struct"),
        "impl_item" => (Type, "impl"),
        "trait_item" => (Type, "trait"),
        "interface_declaration" => (Type, "interface"),
        "enum_item" | "enum_declaration" => (Type, "enum"),
        "mod_item" | "internal_module" => (Type, "module"),
        "type_item" | "type_alias_declaration" | "type_declaration" => (Type, "type"),
        "method_definition" | "method_signature" | "method_declaration" => (Callable, "method"),
        "function_item"
        | "function_signature_item"
        | "function_declaration"
        | "function_definition"
        | "generator_function_declaration"
        | "function_signature" => {
            // A decorated Python method is one node further from its class.
            let holder = node.parent().map(|p| if p.kind() == "decorated_definition" { p.parent().unwrap_or(p) } else { p });
            let member = holder.and_then(|p| p.parent()).is_some_and(|p| {
                matches!(p.kind(), "impl_item" | "trait_item" | "class_definition")
            });
            (Callable, if member { "method" } else { "function" })
        }
        "lexical_declaration" | "variable_declaration" if callable_initializer(node).is_some() => {
            (Callable, "function")
        }
        "public_field_definition"
        | "field_definition"
        | "field_declaration"
        | "property_signature" => (Value, "field"),
        "enum_variant" | "enum_assignment" => (Value, "variant"),
        "const_item" | "static_item" | "const_declaration" | "var_declaration" => (Value, "value"),
        _ => return None,
    })
}

pub(crate) fn is_body(kind: &str) -> bool {
    matches!(
        kind,
        "source_file"
            | "program"
            | "module"
            | "block"
            | "statement_list"
            | "statement_block"
            | "class_body"
            | "interface_body"
            | "enum_body"
            | "declaration_list"
            | "field_declaration_list"
            | "enum_variant_list"
            | "match_block"
            | "switch_body"
            | "switch_case"
            | "switch_default"
    )
}

pub(crate) fn statement_label(kind: &str) -> &'static str {
    match kind {
        "let_declaration"
        | "lexical_declaration"
        | "variable_declaration"
        | "short_var_declaration" => "binding",
        "return_statement" | "return_expression" => "return",
        "if_expression" | "if_statement" | "elif_clause" => "if",
        "match_expression" | "switch_statement" | "expression_switch_statement" => "match",
        "for_expression" | "for_statement" | "for_in_statement" | "while_statement"
        | "while_expression" | "loop_expression" => "loop",
        _ => "statement",
    }
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// The constructs of one file: the file itself first, then everything inside
/// it in source order. `relative` is the file's path from the project root;
/// the file's `parent` is left for the model to set.
///
/// Rust is read in full: types, functions, impls, modules, fields, variants,
/// the numbered `use`/`const`/`static`/macro rows, and the `{header}` and
/// `{footer}` rows of a container. Other languages give their declarations
/// with simple keys (a name, `name()` for a callable), without rows. A file
/// with no grammar gives only itself. Items inside statements (a closure's
/// own functions, a struct in a block) are not read yet.
pub fn extract(relative: &Path, source: &str) -> Vec<Construct> {
    extract_parsed(relative, source, parse_tree(relative, source).as_ref())
}

/// [`extract`] from a tree already parsed from `source` (`None`: no grammar),
/// for a caller that walks the same tree for something else.
pub(crate) fn extract_parsed(
    relative: &Path,
    source: &str,
    parsed: Option<&(CstLanguage, tree_sitter::Tree)>,
) -> Vec<Construct> {
    let key = ConstructKey::file(relative);
    let name = relative
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = Construct {
        key,
        parent: None,
        variant: ScopeVariant::File,
        kind: ConstructKind::File,
        hue: Some(Hue::File),
        name,
        access: Access::Unknown,
        byte_range: 0..source.len(),
        lines: LineSpan { start: 0, end: source.lines().count().saturating_sub(1) },
        decl_line: 0,
        name_range: None,
        children: Vec::new(),
        gate: None,
    };
    let mut walker = Walker { source, out: vec![file], language: None };
    if let Some(&(language, ref tree)) = parsed {
        walker.language = Some(language);
        let root = tree.root_node();
        if matches!(language, CstLanguage::Rust) {
            walker.rust_children(0, root, 0);
        } else {
            walker.generic_walk(0, root, 0, &mut Siblings::default());
        }
    }
    walker.out
}

/// Numbers what shares a parent: duplicates of a segment (`+1`, `+2`) and
/// unnamed constructs by kind (`import.1`).
#[derive(Default)]
struct Siblings {
    seen: HashMap<String, u32>,
    anon: HashMap<String, u32>,
}

impl Siblings {
    /// The segment with its duplicate number among its siblings.
    fn unique(&mut self, segment: Segment) -> Segment {
        let seen = self.seen.entry(segment.to_string()).or_insert(0);
        let dup = *seen;
        *seen += 1;
        segment.with_dup(dup)
    }

    fn anon(&mut self, kind: &str) -> Segment {
        let n = self.anon.entry(kind.to_owned()).or_insert(0);
        *n += 1;
        Segment::Anon { kind: kind.to_owned(), n: *n }
    }
}

struct Walker<'s> {
    source: &'s str,
    /// The file at 0, then its constructs in source order.
    out: Vec<Construct>,
    /// The language of the file, for what its taxonomy says.
    language: Option<CstLanguage>,
}

/// What a construct is made of, before it gets its place in the tree.
struct Facts<'t> {
    kind: ConstructKind,
    segment: Segment,
    name: String,
    name_node: Option<Node<'t>>,
    access: Access,
}

impl Walker<'_> {
    fn text(&self, node: Node<'_>) -> String {
        node.utf8_text(self.source.as_bytes()).unwrap_or_default().trim().to_owned()
    }

    /// The source text of `node` on one line: runs of blanks collapsed, and
    /// none left after a comma (`Reader<'a, R>` reads `Reader<'a,R>`).
    fn one_line(&self, node: Node<'_>) -> String {
        self.text(node).split_whitespace().collect::<Vec<_>>().join(" ").replace(", ", ",")
    }

    /// Adds `node` as the last child of `out[parent]`; returns its index.
    fn add(&mut self, parent: usize, node: Node<'_>, facts: Facts<'_>) -> usize {
        let (start, first_line) = leading_trivia(node);
        let hue = if node.kind() == "function_signature_item" {
            Some(Hue::MethodAlt)
        } else {
            facts.kind.hue()
        };
        let variant = match facts.segment {
            Segment::Anon { .. } | Segment::Header | Segment::Footer => ScopeVariant::Anon,
            _ => ScopeVariant::Named,
        };
        let parent_key = self.out[parent].key.clone();
        let key = parent_key.child(&facts.segment);
        let construct = Construct {
            key: key.clone(),
            parent: Some(parent_key),
            variant,
            kind: facts.kind,
            hue,
            name: facts.name,
            access: facts.access,
            byte_range: start..node.end_byte(),
            lines: LineSpan { start: first_line, end: end_line(node) },
            decl_line: node.start_position().row,
            name_range: facts.name_node.map(|name| name.byte_range()),
            children: Vec::new(),
            gate: cfg_gate(node, self.source),
        };
        self.out[parent].children.push(key);
        self.out.push(construct);
        self.out.len() - 1
    }

    /// Adds a `{header}` or `{footer}` row to `out[parent]`.
    fn add_row(&mut self, parent: usize, kind: ConstructKind, bytes: std::ops::Range<usize>, lines: LineSpan, decl_line: usize) {
        let segment = if kind == ConstructKind::Header { Segment::Header } else { Segment::Footer };
        let parent_key = self.out[parent].key.clone();
        let key = parent_key.child(&segment);
        self.out[parent].children.push(key.clone());
        self.out.push(Construct {
            key,
            parent: Some(parent_key),
            variant: ScopeVariant::Anon,
            kind,
            hue: None,
            name: String::new(),
            access: Access::Unknown,
            byte_range: bytes,
            lines,
            decl_line,
            name_range: None,
            children: Vec::new(),
            gate: None,
        });
    }

    // ----- Rust -----

    /// The items directly inside `container` (a file, a block or a body).
    fn rust_children(&mut self, parent: usize, container: Node<'_>, depth: usize) {
        let mut siblings = Siblings::default();
        let mut cursor = container.walk();
        for node in container.named_children(&mut cursor) {
            if self.out.len() >= MAX_BLOCKS || depth >= MAX_DEPTH {
                return;
            }
            if !node.is_error() {
                self.rust_item(parent, node, depth, &mut siblings);
            }
        }
    }

    fn rust_item(&mut self, parent: usize, node: Node<'_>, depth: usize, siblings: &mut Siblings) {
        let name_node = node.child_by_field_name("name");
        let name = name_node.map(|n| self.text(n)).unwrap_or_default();
        let (kind, segment) = match node.kind() {
            // A struct with no body at all (`struct Heading;`) is numbered, not named.
            "struct_item" if node.child_by_field_name("body").is_none() => {
                (ConstructKind::Struct, siblings.anon("struct"))
            }
            "struct_item" => (ConstructKind::Struct, Segment::Named { name: name.clone(), dup: 0 }),
            "union_item" => (ConstructKind::Union, Segment::Named { name: name.clone(), dup: 0 }),
            "enum_item" => (ConstructKind::Enum, Segment::Named { name: name.clone(), dup: 0 }),
            "trait_item" => (ConstructKind::Trait, Segment::Named { name: name.clone(), dup: 0 }),
            "type_item" => (ConstructKind::TypeAlias, Segment::Named { name: name.clone(), dup: 0 }),
            "enum_variant" => (ConstructKind::Variant, Segment::Named { name: name.clone(), dup: 0 }),
            "field_declaration" => (ConstructKind::Field, Segment::Named { name: name.clone(), dup: 0 }),
            "mod_item" => {
                // `mod tests { .. }` is a scope of its own; a declaration
                // `mod help;` stands for another file and is known by its name.
                let segment = if node.child_by_field_name("body").is_some() {
                    Segment::Mod { name: name.clone(), dup: 0 }
                } else {
                    Segment::Named { name: name.clone(), dup: 0 }
                };
                (ConstructKind::Module, segment)
            }
            "function_item" | "function_signature_item" => {
                let method = declaration(node).is_some_and(|(_, label)| label == "method");
                let kind = if method { ConstructKind::Method } else { ConstructKind::Function };
                (kind, Segment::Fn { name: name.clone(), dup: 0 })
            }
            "impl_item" => {
                let Some(ty) = node.child_by_field_name("type") else { return };
                let header = match node.child_by_field_name("trait") {
                    Some(tr) => format!("{} for {}", self.one_line(tr), self.one_line(ty)),
                    None => self.one_line(ty),
                };
                let kind = if node.child_by_field_name("trait").is_some() {
                    ConstructKind::TraitImpl
                } else {
                    ConstructKind::Impl
                };
                (kind, Segment::Impl { header, dup: 0 })
            }
            "use_declaration" => (ConstructKind::Import, siblings.anon("import")),
            "const_item" => (ConstructKind::Const, siblings.anon("const")),
            "static_item" => (ConstructKind::Static, siblings.anon("static")),
            "macro_definition" => (ConstructKind::Macro, siblings.anon("macro")),
            "inner_attribute_item" => (ConstructKind::InnerAttribute, siblings.anon("inner_attribute")),
            "associated_type" => (ConstructKind::AssociatedType, siblings.anon("associated_type")),
            _ => return,
        };
        let segment = match segment {
            Segment::Anon { .. } => segment,
            other => siblings.unique(other),
        };
        let (name, name_node) = match node.kind() {
            "impl_item" => {
                let ty = node.child_by_field_name("type");
                (ty.map(|ty| self.one_line(ty)).unwrap_or_default(), ty)
            }
            "use_declaration" => (
                node.child_by_field_name("argument").map(|a| self.one_line(a)).unwrap_or_default(),
                None,
            ),
            _ => (name, name_node),
        };
        let facts = Facts { kind, segment, name, name_node, access: rust_access(node, self.source) };
        let at = self.add(parent, node, facts);

        match node.kind() {
            "struct_item" | "union_item" | "enum_item" | "trait_item" | "impl_item" | "mod_item" => {
                self.rust_container(at, node, depth, true);
            }
            "enum_variant" => self.rust_container(at, node, depth, false),
            "function_item" => {
                if let Some(body) = node.child_by_field_name("body") {
                    self.rust_children(at, body, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// The body of a container, between its `{header}` and `{footer}` rows
    /// when `rows` and the body is delimited: `{ }` for most, `( )` for a tuple
    /// struct, whose fields are told apart by the kind of their type.
    fn rust_container(&mut self, at: usize, node: Node<'_>, depth: usize, rows: bool) {
        let body = node.child_by_field_name("body").filter(|body| {
            matches!(
                body.kind(),
                "declaration_list" | "field_declaration_list" | "enum_variant_list" | "ordered_field_declaration_list"
            )
        });
        let delimited = if rows { body } else { None };
        if let Some(body) = delimited {
            let start = self.out[at].byte_range.start;
            let first = self.out[at].lines.start;
            let row = body.start_position().row;
            self.add_row(at, ConstructKind::Header, start..body.start_byte() + 1, LineSpan { start: first, end: row }, node.start_position().row);
        }
        if let Some(body) = body {
            if body.kind() == "ordered_field_declaration_list" {
                if rows {
                    self.rust_tuple_fields(at, body);
                }
            } else {
                self.rust_children(at, body, depth + 1);
            }
        }
        if let Some(body) = delimited {
            let row = body.end_position().row;
            self.add_row(at, ConstructKind::Footer, body.end_byte().saturating_sub(1)..node.end_byte(), LineSpan { start: row, end: row }, row);
        }
    }

    /// The fields of a tuple struct have no names: each is numbered under the
    /// kind of its type (`generic_type.1`, `primitive_type.1`).
    fn rust_tuple_fields(&mut self, at: usize, list: Node<'_>) {
        let mut siblings = Siblings::default();
        let mut cursor = list.walk();
        for field in list.named_children(&mut cursor) {
            if self.out.len() >= MAX_BLOCKS {
                return;
            }
            if matches!(field.kind(), "visibility_modifier" | "attribute_item") || field.kind().contains("comment") {
                continue;
            }
            let facts = Facts {
                kind: ConstructKind::Field,
                segment: siblings.anon(field.kind()),
                name: String::new(),
                name_node: None,
                access: Access::Unknown,
            };
            self.add(at, field, facts);
        }
    }

    // ----- Other languages -----

    fn generic_walk(&mut self, parent: usize, node: Node<'_>, depth: usize, siblings: &mut Siblings) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if self.out.len() >= MAX_BLOCKS || depth >= MAX_DEPTH {
                return;
            }
            self.generic_visit(parent, child, depth, siblings);
        }
    }

    fn generic_visit(&mut self, parent: usize, node: Node<'_>, depth: usize, siblings: &mut Siblings) {
        let kind = node.kind();
        if node.is_error() || kind.contains("comment") || kind == "attribute_item" {
            return;
        }
        let language = self.language.unwrap_or(CstLanguage::JavaScript);
        // An import is a row without a name, numbered under its parent.
        if taxonomy::is_import(language, kind) {
            let facts = Facts {
                kind: ConstructKind::Import,
                segment: siblings.anon("import"),
                name: self.text(node).lines().next().unwrap_or_default().to_owned(),
                name_node: None,
                access: Access::Unknown,
            };
            self.add(parent, node, facts);
            return;
        }
        if let Some((group, label)) = declaration(node) {
            // A Go `type` is named by its spec, which also says what it is.
            let go_type = (kind == "type_declaration").then(|| taxonomy::go_type_spec(node)).flatten();
            let name_node = go_type.and_then(|spec| spec.child_by_field_name("name")).or_else(|| name_node(node));
            let name = name_node.map(|n| self.text(n)).unwrap_or_default();
            let line_one = name.lines().next().unwrap_or_default().to_owned();
            let segment = if line_one.is_empty() {
                siblings.anon(label)
            } else if group == BlockKind::Callable {
                siblings.unique(Segment::Fn { name: line_one.clone(), dup: 0 })
            } else {
                siblings.unique(Segment::Named { name: line_one.clone(), dup: 0 })
            };
            let facts = Facts {
                kind: if go_type.is_some() { taxonomy::go_type_kind(node) } else { kind_of_label(label) },
                segment,
                access: taxonomy::access(language, node, self.source, &line_one),
                name: line_one,
                name_node,
            };
            let at = self.add(parent, node, facts);
            let owner = callable_initializer(node).unwrap_or(node);
            // The fields of a Go struct are in the type its spec names.
            let go_fields = go_type
                .and_then(|spec| spec.child_by_field_name("type"))
                .filter(|ty| ty.kind() == "struct_type")
                .and_then(|ty| ty.named_child(0))
                .filter(|list| is_body(list.kind()));
            if let Some(body) = go_fields.or_else(|| owner.child_by_field_name("body").filter(|body| is_body(body.kind()))) {
                self.generic_walk(at, body, depth + 1, &mut Siblings::default());
            }
        } else if is_body(kind)
            || matches!(kind, "export_statement" | "decorated_definition")
            // A TypeScript `namespace X { }` is a statement that holds the module.
            || (kind == "expression_statement" && node.named_child(0).is_some_and(|child| child.kind() == "internal_module"))
        {
            self.generic_walk(parent, node, depth, siblings);
        }
    }
}

/// The kind for the word [`declaration`] gives.
fn kind_of_label(label: &str) -> ConstructKind {
    match label {
        "class" => ConstructKind::Class,
        "struct" => ConstructKind::Struct,
        "impl" => ConstructKind::Impl,
        "trait" => ConstructKind::Trait,
        "interface" => ConstructKind::Interface,
        "enum" => ConstructKind::Enum,
        "module" => ConstructKind::Module,
        "type" => ConstructKind::TypeAlias,
        "method" => ConstructKind::Method,
        "function" => ConstructKind::Function,
        "field" => ConstructKind::Field,
        "variant" => ConstructKind::Variant,
        _ => ConstructKind::Const,
    }
}

/// How visible a Rust item is: its `pub` modifier, or nothing to speak of for
/// what takes its container's: variants and members of traits and trait impls.
fn rust_access(node: Node<'_>, source: &str) -> Access {
    if node.kind() == "enum_variant" || node.kind() == "impl_item" {
        return Access::Unknown;
    }
    let owner = node.parent().and_then(|body| body.parent());
    if owner.is_some_and(|owner| {
        owner.kind() == "trait_item"
            || (owner.kind() == "impl_item" && owner.child_by_field_name("trait").is_some())
    }) {
        return Access::Unknown;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            let text = child.utf8_text(source.as_bytes()).unwrap_or_default().trim();
            return if text == "pub" { Access::Public } else { Access::CratePublic };
        }
    }
    Access::Private
}

/// Where a construct starts once its doc comments and attributes are counted
/// in: the byte and the line. A blank line ends the run.
fn leading_trivia(node: Node<'_>) -> (usize, usize) {
    let mut start = node.start_byte();
    let mut line = node.start_position().row;
    let mut current = node;
    while let Some(previous) = current.prev_sibling() {
        let attached = match previous.kind() {
            "attribute_item" => true,
            "line_comment" | "block_comment" => previous.child_by_field_name("outer").is_some(),
            _ => false,
        };
        if !attached || previous.end_position().row + 1 < current.start_position().row {
            break;
        }
        start = previous.start_byte();
        line = previous.start_position().row;
        current = previous;
    }
    (start, line)
}

/// The condition of the `#[cfg(...)]` attribute attached to `node`, as
/// `cfg(test)`; the first one when there are several. `cfg_attr` is not a
/// condition of the item itself.
fn cfg_gate(node: Node<'_>, source: &str) -> Option<String> {
    let mut current = node;
    while let Some(previous) = current.prev_sibling() {
        match previous.kind() {
            "attribute_item" => {
                let text = previous.utf8_text(source.as_bytes()).ok()?;
                let inner = text.trim().strip_prefix("#[")?.strip_suffix(']')?.trim();
                if inner.starts_with("cfg(") {
                    return Some(inner.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            "line_comment" | "block_comment" => {}
            _ => break,
        }
        current = previous;
    }
    None
}

/// The last line of `node`; a node ending at column 0 does not cover that line.
fn end_line(node: Node<'_>) -> usize {
    let end = node.end_position();
    let start = node.start_position().row;
    if end.column == 0 { end.row.saturating_sub(1).max(start) } else { end.row }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const RUST: &str = r#"//! Crate docs.

use std::fmt;
use std::io::{self, Write};

/// A worker.
#[derive(Debug)]
pub struct WorkerState {
    /// How to scan.
    pub config: Config,
    count: usize,
}

impl WorkerState {
    /// Scans.
    pub fn scan(&self) -> usize {
        fn helper() {}
        self.count
    }

    pub(crate) fn new() -> Self {
        todo!()
    }
}

impl fmt::Display for WorkerState {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        Ok(())
    }
}

impl<W> Standard<W> {
    fn sink(&self) {}
}

impl<W> Standard<W> {
    fn flush(&self) {}
}

pub trait Flag {
    type Value;
    fn name(&self) -> &str;
}

pub enum Mode {
    Fast,
    Slow { n: u8 },
}

const LIMIT: usize = 3;
static NAME: &str = "x";
macro_rules! twice { ($e:expr) => { $e + $e }; }
pub type Alias = u8;

mod tests {
    fn it_works() {}
}
"#;

    fn keys(path: &str, source: &str) -> Vec<String> {
        extract(Path::new(path), source).iter().map(|c| c.key.to_string()).collect()
    }

    fn find<'a>(all: &'a [Construct], key: &str) -> &'a Construct {
        all.iter().find(|c| c.key.as_str() == key).unwrap_or_else(|| panic!("no construct {key}"))
    }

    #[test]
    fn a_rust_file_gives_every_construct_a_key_in_source_order() {
        let expected = [
            "lib.rs",
            "lib.rs::import.1",
            "lib.rs::import.2",
            "lib.rs::WorkerState",
            "lib.rs::WorkerState::{header}",
            "lib.rs::WorkerState::config",
            "lib.rs::WorkerState::count",
            "lib.rs::WorkerState::{footer}",
            "lib.rs::impl WorkerState",
            "lib.rs::impl WorkerState::{header}",
            "lib.rs::impl WorkerState::scan()",
            "lib.rs::impl WorkerState::scan()::helper()",
            "lib.rs::impl WorkerState::new()",
            "lib.rs::impl WorkerState::{footer}",
            "lib.rs::impl fmt::Display for WorkerState",
            "lib.rs::impl fmt::Display for WorkerState::{header}",
            "lib.rs::impl fmt::Display for WorkerState::fmt()",
            "lib.rs::impl fmt::Display for WorkerState::{footer}",
            "lib.rs::impl Standard<W>",
            "lib.rs::impl Standard<W>::{header}",
            "lib.rs::impl Standard<W>::sink()",
            "lib.rs::impl Standard<W>::{footer}",
            "lib.rs::impl Standard<W>+1",
            "lib.rs::impl Standard<W>+1::{header}",
            "lib.rs::impl Standard<W>+1::flush()",
            "lib.rs::impl Standard<W>+1::{footer}",
            "lib.rs::Flag",
            "lib.rs::Flag::{header}",
            "lib.rs::Flag::associated_type.1",
            "lib.rs::Flag::name()",
            "lib.rs::Flag::{footer}",
            "lib.rs::Mode",
            "lib.rs::Mode::{header}",
            "lib.rs::Mode::Fast",
            "lib.rs::Mode::Slow",
            "lib.rs::Mode::Slow::n",
            "lib.rs::Mode::{footer}",
            "lib.rs::const.1",
            "lib.rs::static.1",
            "lib.rs::macro.1",
            "lib.rs::Alias",
            "lib.rs::mod tests",
            "lib.rs::mod tests::{header}",
            "lib.rs::mod tests::it_works()",
            "lib.rs::mod tests::{footer}",
        ];
        assert_eq!(keys("lib.rs", RUST), expected);
    }

    #[test]
    fn keys_are_unique_and_every_child_points_back_to_its_parent() {
        let all = extract(Path::new("lib.rs"), RUST);
        let unique: BTreeSet<_> = all.iter().map(|c| &c.key).collect();
        assert_eq!(unique.len(), all.len());
        for construct in &all {
            for child in &construct.children {
                assert_eq!(find(&all, child.as_str()).parent.as_ref(), Some(&construct.key));
            }
        }
    }

    #[test]
    fn a_construct_covers_its_doc_comments_and_attributes() {
        let all = extract(Path::new("lib.rs"), RUST);
        let state = find(&all, "lib.rs::WorkerState");
        assert_eq!(state.lines.start, 5, "the doc comment");
        assert_eq!(state.decl_line, 7, "the `pub struct` line");
        assert!(RUST[state.byte_range.clone()].starts_with("/// A worker.\n#[derive(Debug)]\npub struct"));
        assert!(RUST[state.byte_range.clone()].ends_with('}'));
        let config = find(&all, "lib.rs::WorkerState::config");
        assert!(RUST[config.byte_range.clone()].starts_with("/// How to scan."));
        assert_eq!(&RUST[config.name_range.clone().unwrap()], "config");
        // An inner doc comment on the crate is not attached to the first item.
        assert_eq!(find(&all, "lib.rs::import.1").lines.start, 2);
    }

    #[test]
    fn containers_have_a_header_and_a_footer_row() {
        let all = extract(Path::new("lib.rs"), RUST);
        let header = find(&all, "lib.rs::impl WorkerState::{header}");
        assert_eq!(&RUST[header.byte_range.clone()], "impl WorkerState {");
        assert_eq!(header.kind, ConstructKind::Header);
        assert_eq!(header.variant, ScopeVariant::Anon);
        let footer = find(&all, "lib.rs::impl WorkerState::{footer}");
        assert_eq!(&RUST[footer.byte_range.clone()], "}");
        let state_header = find(&all, "lib.rs::WorkerState::{header}");
        assert!(RUST[state_header.byte_range.clone()].starts_with("/// A worker."));
        assert!(RUST[state_header.byte_range.clone()].ends_with("pub struct WorkerState {"));
        // The rows are the first and last children.
        let state = find(&all, "lib.rs::WorkerState");
        assert_eq!(state.children.first().unwrap().as_str(), "lib.rs::WorkerState::{header}");
        assert_eq!(state.children.last().unwrap().as_str(), "lib.rs::WorkerState::{footer}");
        // A function is one block: no rows.
        assert!(find(&all, "lib.rs::impl WorkerState::scan()").children.iter().all(|c| !c.as_str().contains('{')));
    }

    #[test]
    fn kinds_access_and_hues_follow_the_declaration() {
        let all = extract(Path::new("lib.rs"), RUST);
        let kind = |key: &str| find(&all, key).kind;
        assert_eq!(kind("lib.rs::WorkerState"), ConstructKind::Struct);
        assert_eq!(kind("lib.rs::impl WorkerState"), ConstructKind::Impl);
        assert_eq!(kind("lib.rs::impl fmt::Display for WorkerState"), ConstructKind::TraitImpl);
        assert_eq!(kind("lib.rs::impl WorkerState::scan()"), ConstructKind::Method);
        assert_eq!(kind("lib.rs::impl WorkerState::scan()::helper()"), ConstructKind::Function);
        assert_eq!(kind("lib.rs::Mode::Fast"), ConstructKind::Variant);
        assert_eq!(kind("lib.rs::WorkerState::config"), ConstructKind::Field);
        assert_eq!(kind("lib.rs::mod tests"), ConstructKind::Module);
        assert_eq!(kind("lib.rs::Alias"), ConstructKind::TypeAlias);

        let access = |key: &str| find(&all, key).access;
        assert_eq!(access("lib.rs::WorkerState"), Access::Public);
        assert_eq!(access("lib.rs::WorkerState::config"), Access::Public);
        assert_eq!(access("lib.rs::WorkerState::count"), Access::Private);
        assert_eq!(access("lib.rs::impl WorkerState::new()"), Access::CratePublic);
        assert_eq!(access("lib.rs::impl WorkerState::scan()"), Access::Public);
        assert_eq!(access("lib.rs::impl fmt::Display for WorkerState::fmt()"), Access::Unknown);
        assert_eq!(access("lib.rs::Flag::name()"), Access::Unknown);
        assert_eq!(access("lib.rs::Mode::Fast"), Access::Unknown);

        assert_eq!(find(&all, "lib.rs::WorkerState").hue, Some(Hue::Type));
        assert_eq!(find(&all, "lib.rs::Flag::name()").hue, Some(Hue::MethodAlt));
        assert_eq!(find(&all, "lib.rs::impl fmt::Display for WorkerState").hue, Some(Hue::Trait));
        assert_eq!(find(&all, "lib.rs::const.1").hue, None);
    }

    #[test]
    fn an_item_under_a_cfg_attribute_knows_its_condition() {
        let source = "#[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n\n/// Doc.\n#[cfg(all(unix, feature = \"x\"))]\n#[inline]\nfn only_unix() {}\n\n#[cfg_attr(test, allow(dead_code))]\nfn plain() {}\n\nfn free() {}\n";
        let all = extract(Path::new("lib.rs"), source);
        assert_eq!(find(&all, "lib.rs::mod tests").gate.as_deref(), Some("cfg(test)"));
        assert_eq!(find(&all, "lib.rs::only_unix()").gate.as_deref(), Some("cfg(all(unix, feature = \"x\"))"));
        assert_eq!(find(&all, "lib.rs::plain()").gate, None, "cfg_attr is not a condition of the item");
        assert_eq!(find(&all, "lib.rs::free()").gate, None);
        assert_eq!(find(&all, "lib.rs::mod tests::helper()").gate, None, "what is inside is not itself gated");
    }

    #[test]
    fn two_items_with_the_same_name_get_a_duplicate_number() {
        let source = "fn run() {}\n#[cfg(test)]\nfn run() {}\nenum A {}\nenum A {}\n";
        assert_eq!(
            keys("a.rs", source),
            [
                "a.rs",
                "a.rs::run()",
                "a.rs::run()+1",
                "a.rs::A",
                "a.rs::A::{header}",
                "a.rs::A::{footer}",
                "a.rs::A+1",
                "a.rs::A+1::{header}",
                "a.rs::A+1::{footer}",
            ]
        );
    }

    #[test]
    fn a_struct_without_a_body_is_numbered_and_a_tuple_struct_has_anonymous_fields() {
        let source = "struct Unit;\nstruct Pair(u8, Vec<u8>);\nstruct Other;\n";
        assert_eq!(
            keys("a.rs", source),
            [
                "a.rs",
                "a.rs::struct.1",
                "a.rs::Pair",
                "a.rs::Pair::{header}",
                "a.rs::Pair::primitive_type.1",
                "a.rs::Pair::generic_type.1",
                "a.rs::Pair::{footer}",
                "a.rs::struct.2",
            ]
        );
        let all = extract(Path::new("a.rs"), source);
        let header = find(&all, "a.rs::Pair::{header}");
        assert_eq!(&source[header.byte_range.clone()], "struct Pair(");
        assert_eq!(&source[find(&all, "a.rs::Pair::{footer}").byte_range.clone()], ");");
        assert_eq!(find(&all, "a.rs::struct.1").kind, ConstructKind::Struct);
        assert_eq!(find(&all, "a.rs::struct.1").name, "Unit");
    }

    #[test]
    fn a_module_declaration_is_named_and_an_inline_module_is_a_scope() {
        assert_eq!(
            keys("lib.rs", "mod help;\nmod inner {\n    fn f() {}\n}\n"),
            [
                "lib.rs",
                "lib.rs::help",
                "lib.rs::mod inner",
                "lib.rs::mod inner::{header}",
                "lib.rs::mod inner::f()",
                "lib.rs::mod inner::{footer}",
            ]
        );
    }

    #[test]
    fn an_impl_header_is_one_line_without_blanks_after_commas() {
        let source = "impl<'a, W: Write> Reader<'a, W> {}\nimpl<'a,\n R> Iterator for Reader<'a, R> {}\n";
        let k = keys("a.rs", source);
        assert_eq!(k[1], "a.rs::impl Reader<'a,W>");
        assert!(k.contains(&"a.rs::impl Iterator for Reader<'a,R>".to_owned()), "{k:?}");
    }

    #[test]
    fn extraction_is_deterministic() {
        assert_eq!(extract(Path::new("lib.rs"), RUST), extract(Path::new("lib.rs"), RUST));
    }

    #[test]
    fn a_blank_line_at_the_top_moves_lines_but_not_keys() {
        let before = extract(Path::new("lib.rs"), RUST);
        let after = extract(Path::new("lib.rs"), &format!("\n{RUST}"));
        let keys = |all: &[Construct]| all.iter().map(|c| c.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&before), keys(&after));
        let line = |all: &[Construct], key: &str| find(all, key).decl_line;
        assert_eq!(line(&after, "lib.rs::WorkerState"), line(&before, "lib.rs::WorkerState") + 1);
    }

    #[test]
    fn renaming_a_function_changes_its_key_and_its_children_only() {
        let before: BTreeSet<_> = keys("lib.rs", RUST).into_iter().collect();
        let after: BTreeSet<_> =
            keys("lib.rs", &RUST.replace("pub fn scan(", "pub fn scan_all(")).into_iter().collect();
        let removed: BTreeSet<_> = before.difference(&after).cloned().collect();
        let added: BTreeSet<_> = after.difference(&before).cloned().collect();
        assert_eq!(
            removed,
            BTreeSet::from([
                "lib.rs::impl WorkerState::scan()".to_owned(),
                "lib.rs::impl WorkerState::scan()::helper()".to_owned(),
            ])
        );
        assert_eq!(
            added,
            BTreeSet::from([
                "lib.rs::impl WorkerState::scan_all()".to_owned(),
                "lib.rs::impl WorkerState::scan_all()::helper()".to_owned(),
            ])
        );
    }

    #[test]
    fn a_file_without_a_grammar_is_only_itself_and_broken_syntax_does_not_panic() {
        assert_eq!(keys("notes/todo.txt", "anything"), ["notes/todo.txt"]);
        let broken = keys("a.rs", "struct { fn ( impl x for {\n");
        assert_eq!(broken[0], "a.rs");
        let empty = extract(Path::new("a.rs"), "");
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].lines, LineSpan { start: 0, end: 0 });
    }

    #[test]
    fn other_languages_get_simple_keys() {
        assert_eq!(
            keys("a.ts", "export class A { m() {} }\nexport const f = () => 1;\n"),
            ["a.ts", "a.ts::A", "a.ts::A::m()", "a.ts::f()"]
        );
        assert_eq!(
            keys("a.py", "class A:\n    def m(self):\n        pass\n\ndef f():\n    pass\n"),
            ["a.py", "a.py::A", "a.py::A::m()", "a.py::f()"]
        );
        let go = keys("a.go", "package a\n\nfunc F() {}\n\nfunc (t T) M() {}\n");
        assert!(go.contains(&"a.go::F()".to_owned()) && go.contains(&"a.go::M()".to_owned()), "{go:?}");
    }

    /// `(key, kind, access)` of every construct of a file but the file.
    fn rows(path: &str, source: &str) -> Vec<(String, ConstructKind, Access)> {
        extract(Path::new(path), source).iter().skip(1).map(|c| (c.key.to_string(), c.kind, c.access)).collect()
    }

    fn row(key: &str, kind: ConstructKind, access: Access) -> (String, ConstructKind, Access) {
        (key.to_owned(), kind, access)
    }

    #[test]
    fn typescript_constructs_have_keys_kinds_and_the_visibility_their_modifiers_give() {
        use Access::{Private, Public, Unknown};
        use ConstructKind as K;
        let source = "import { Entity } from './entity';\nimport type { Id } from './id';\n\nexport interface Priced {\n  price: number;\n  total(): number;\n}\n\nexport enum Size { Small = 1, Large = 2 }\n\nexport type Money = number;\n\nexport abstract class Cart implements Priced {\n  private items: number[] = [];\n  #secret = 1;\n  price = 0;\n  protected add(n: number) { this.items.push(n); }\n  total(): number { return 0; }\n}\n\nfunction helper() {}\nexport const make = () => new Map();\nnamespace Inner { export function f() {} }\n";
        assert_eq!(
            rows("shop.ts", source),
            [
                row("shop.ts::import.1", K::Import, Unknown),
                row("shop.ts::import.2", K::Import, Unknown),
                row("shop.ts::Priced", K::Interface, Public),
                row("shop.ts::Priced::price", K::Field, Unknown),
                row("shop.ts::Priced::total()", K::Method, Unknown),
                row("shop.ts::Size", K::Enum, Public),
                row("shop.ts::Size::Small", K::Variant, Unknown),
                row("shop.ts::Size::Large", K::Variant, Unknown),
                row("shop.ts::Money", K::TypeAlias, Public),
                row("shop.ts::Cart", K::Class, Public),
                row("shop.ts::Cart::items", K::Field, Private),
                row("shop.ts::Cart::#secret", K::Field, Private),
                row("shop.ts::Cart::price", K::Field, Public),
                row("shop.ts::Cart::add()", K::Method, Private),
                row("shop.ts::Cart::total()", K::Method, Public),
                row("shop.ts::helper()", K::Function, Private),
                row("shop.ts::make()", K::Function, Public),
                row("shop.ts::Inner", K::Module, Private),
                row("shop.ts::Inner::f()", K::Function, Public),
            ]
        );
        // The same file as TSX reads the same.
        assert_eq!(rows("shop.tsx", source).len(), 19);
    }

    #[test]
    fn javascript_constructs_have_keys_kinds_and_visibility_by_export() {
        use Access::{Private, Public, Unknown};
        use ConstructKind as K;
        let source = "import fs from 'fs';\n\nexport class Cart {\n  items = [];\n  #count = 0;\n  add(n) { this.items.push(n); }\n}\n\nfunction helper() {}\nexport const make = () => 1;\n";
        assert_eq!(
            rows("shop.js", source),
            [
                row("shop.js::import.1", K::Import, Unknown),
                row("shop.js::Cart", K::Class, Public),
                row("shop.js::Cart::items", K::Field, Public),
                row("shop.js::Cart::#count", K::Field, Private),
                row("shop.js::Cart::add()", K::Method, Public),
                row("shop.js::helper()", K::Function, Private),
                row("shop.js::make()", K::Function, Public),
            ]
        );
    }

    #[test]
    fn python_constructs_have_keys_kinds_and_visibility_by_the_underscore() {
        use Access::{Private, Public, Unknown};
        use ConstructKind as K;
        let source = "import os\nfrom .models import Item\n\n\nclass Cart:\n    def __init__(self):\n        self.items = []\n\n    def _hidden(self):\n        pass\n\n    @property\n    def total(self):\n        return 0\n\n\ndef make():\n    return Cart()\n\n\ndef _private():\n    pass\n";
        assert_eq!(
            rows("shop.py", source),
            [
                row("shop.py::import.1", K::Import, Unknown),
                row("shop.py::import.2", K::Import, Unknown),
                row("shop.py::Cart", K::Class, Public),
                row("shop.py::Cart::__init__()", K::Method, Public),
                row("shop.py::Cart::_hidden()", K::Method, Private),
                row("shop.py::Cart::total()", K::Method, Public),
                row("shop.py::make()", K::Function, Public),
                row("shop.py::_private()", K::Function, Private),
            ]
        );
    }

    #[test]
    fn go_constructs_have_keys_kinds_and_visibility_by_the_capital() {
        use Access::{Private, Public, Unknown};
        use ConstructKind as K;
        let source = "package shop\n\nimport (\n\t\"fmt\"\n)\n\ntype Cart struct {\n\tItems []int\n\ttotal int\n}\n\ntype Priced interface {\n\tTotal() int\n}\n\ntype Money int\n\nconst Limit = 3\n\nfunc New() *Cart { return &Cart{} }\n\nfunc (c *Cart) Total() int { return c.total }\n\nfunc helper() { fmt.Println() }\n";
        assert_eq!(
            rows("shop.go", source),
            [
                row("shop.go::import.1", K::Import, Unknown),
                row("shop.go::Cart", K::Struct, Public),
                row("shop.go::Cart::Items", K::Field, Public),
                row("shop.go::Cart::total", K::Field, Private),
                row("shop.go::Priced", K::Interface, Public),
                row("shop.go::Money", K::TypeAlias, Public),
                row("shop.go::value.1", K::Const, Unknown),
                row("shop.go::New()", K::Function, Public),
                row("shop.go::Total()", K::Method, Public),
                row("shop.go::helper()", K::Function, Private),
            ]
        );
    }

    #[test]
    fn the_keys_of_the_other_languages_are_stable_as_rusts_are() {
        for (path, source) in [
            ("a.ts", "export class A { m() {} }\nfunction f() {}\n"),
            ("a.py", "class A:\n    def m(self):\n        pass\n"),
            ("a.go", "package a\n\ntype T struct { X int }\n\nfunc F() {}\n"),
        ] {
            let before = keys(path, source);
            // The same text gives the same keys, and a blank line at the top
            // moves lines but not keys.
            assert_eq!(keys(path, source), before, "{path}");
            assert_eq!(keys(path, &format!("\n{source}")), before, "{path}");
            // Every key is unique and every construct is in a table row.
            let unique: std::collections::HashSet<&String> = before.iter().collect();
            assert_eq!(unique.len(), before.len(), "{path}");
        }
    }

    #[test]
    fn the_file_construct_knows_its_name_and_extent() {
        let all = extract(Path::new("src/walk.rs"), "fn a() {}\n");
        let file = &all[0];
        assert_eq!(file.key.as_str(), "src/walk.rs");
        assert_eq!(file.name, "walk.rs");
        assert_eq!((file.kind, file.variant, file.hue), (ConstructKind::File, ScopeVariant::File, Some(Hue::File)));
        assert_eq!(file.byte_range, 0..10);
        assert_eq!(file.children, [ConstructKey::new("src/walk.rs::a()")]);
        assert!(file.parent.is_none());
    }
}
