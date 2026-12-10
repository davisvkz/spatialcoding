//! The statement around a position of a source file, found with tree-sitter.
//!
//! Language servers answer with positions; an edge needs the statement there:
//! the closest ancestor whose parent holds statements. When a body (block)
//! of that statement starts after the position, the span stops before it, so a
//! type in a function signature or a decorator marks only the header.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tree_sitter::{Node, Tree};

use super::LineSpan;
use crate::analysis::cst::{parse_tree, CstLanguage};

/// Longer statements (a big JSX `return (…)`, a long literal) shrink to the
/// line of the position itself.
const MAX_STATEMENT_LINES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Rust,
    Ts,
    Python,
    Go,
    Java,
}

impl Family {
    fn of(lang: CstLanguage) -> Self {
        match lang {
            CstLanguage::Rust => Family::Rust,
            CstLanguage::TypeScript | CstLanguage::Tsx | CstLanguage::JavaScript => Family::Ts,
            CstLanguage::Python => Family::Python,
            CstLanguage::Go => Family::Go,
            CstLanguage::Java => Family::Java,
        }
    }

    /// Nodes whose children are statements.
    fn is_block_like(self, kind: &str) -> bool {
        match self {
            Family::Rust => matches!(
                kind,
                "source_file"
                    | "block"
                    | "declaration_list"
                    | "field_declaration_list"
                    | "enum_variant_list"
                    | "match_block"
            ),
            Family::Ts => matches!(
                kind,
                "program"
                    | "statement_block"
                    | "class_body"
                    | "interface_body"
                    | "enum_body"
                    | "object_type"
                    | "switch_case"
                    | "switch_default"
                    | "else_clause"
            ),
            Family::Python => matches!(kind, "module" | "block"),
            Family::Go => matches!(kind, "source_file" | "statement_list"),
            Family::Java => matches!(
                kind,
                "program"
                    | "block"
                    | "class_body"
                    | "interface_body"
                    | "enum_body"
                    | "enum_body_declarations"
                    | "annotation_type_body"
                    | "constructor_body"
                    | "switch_block_statement_group"
            ),
        }
    }

    /// The body of a compound statement (a function, a class, an `if`).
    fn is_body(self, kind: &str) -> bool {
        self.is_block_like(kind) || kind == "block"
    }

    fn is_import(self, node: Node) -> bool {
        let kind = node.kind();
        match self {
            Family::Rust => matches!(kind, "use_declaration" | "extern_crate_declaration"),
            Family::Ts => {
                kind == "import_statement"
                    || (kind == "export_statement" && node.child_by_field_name("source").is_some())
            }
            Family::Python => matches!(
                kind,
                "import_statement" | "import_from_statement" | "future_import_statement"
            ),
            Family::Go | Family::Java => kind == "import_declaration",
        }
    }
}

/// The statement at a position: its lines, and whether it is an import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statement {
    pub span: LineSpan,
    pub is_import: bool,
}

/// Parses each file once and answers [`Statement`] lookups in it.
#[derive(Default)]
pub struct StatementFinder {
    trees: HashMap<PathBuf, Option<(Family, Arc<Tree>)>>,
    /// Trees parsed elsewhere, by path, with the hash of the text each was
    /// parsed from: used instead of parsing when the text is the same.
    known: HashMap<PathBuf, (u64, super::local::Parsed)>,
    /// Where each line of a file starts, so a position is found without
    /// reading the file from its start (a finder sees one text per path).
    lines: HashMap<PathBuf, Vec<usize>>,
}

impl StatementFinder {
    /// A finder that takes the trees of `known` (the dependency analysis
    /// keeps one per open file) for the files whose text they were parsed
    /// from, and parses only the others. Parsing every file that uses a
    /// symbol again was most of the time spent applying the edges.
    pub(crate) fn with_known(known: HashMap<PathBuf, (u64, super::local::Parsed)>) -> Self {
        Self { trees: HashMap::new(), known, lines: HashMap::new() }
    }

    /// [`byte_offset`] in `content`, the text of `path`, with the starts of
    /// its lines found once.
    pub fn offset(&mut self, path: &Path, content: &str, line: usize, character: usize) -> Option<usize> {
        let starts = self.lines.entry(path.to_path_buf()).or_insert_with(|| {
            std::iter::once(0).chain(content.match_indices('\n').map(|(at, _)| at + 1)).collect()
        });
        Some(offset_in_line(content, *starts.get(line)?, character))
    }

    /// The `(line, start, end)` of a one-line range, in bytes from the start
    /// of the line; `None` when it spans lines.
    pub fn name_span(&mut self, path: &Path, content: &str, start: crate::analysis::lsp::Position, end: crate::analysis::lsp::Position) -> Option<(usize, usize, usize)> {
        if start.line != end.line {
            return None;
        }
        let line_start = self.offset(path, content, start.line, 0)?;
        let from = self.offset(path, content, start.line, start.character)?;
        let to = self.offset(path, content, start.line, end.character)?;
        Some((start.line, from - line_start, to - line_start))
    }

    fn tree(&mut self, path: &Path, content: &str) -> Option<&(Family, Arc<Tree>)> {
        let known = &self.known;
        self.trees
            .entry(path.to_path_buf())
            .or_insert_with(|| match known.get(path) {
                Some((hash, parsed)) if *hash == super::local::hash_text(content) => {
                    parsed.as_ref().map(|(lang, tree)| (Family::of(*lang), tree.clone()))
                }
                _ => parse_tree(path, content).map(|(lang, tree)| (Family::of(lang), Arc::new(tree))),
            })
            .as_ref()
    }

    /// Classifies an already proven binding (LSP reference), never a name
    /// search. Attributes/arguments inside JSX or class bodies stay references.
    pub fn relationship_at(
        &mut self,
        path: &Path,
        content: &str,
        line: usize,
        character: usize,
    ) -> crate::edges::style::RelationshipType {
        use crate::edges::style::RelationshipType;
        if self.at(path, content, line, character).is_import {
            return RelationshipType::Imports;
        }
        let Some(offset) = self.offset(path, content, line, character) else {
            return RelationshipType::References;
        };
        let Some((_, tree)) = self.trees.get(path).and_then(Option::as_ref) else {
            return RelationshipType::References;
        };
        let Some(node) = tree.root_node().descendant_for_byte_range(offset, offset) else {
            return RelationshipType::References;
        };
        let contains =
            |container: Node| container.start_byte() <= offset && offset < container.end_byte();
        let mut current = Some(node);
        while let Some(n) = current {
            if matches!(
                n.kind(),
                "type_arguments" | "keyword_argument" | "argument_list" | "arguments"
            ) && !n.parent().is_some_and(|p| p.kind() == "class_definition")
            {
                return RelationshipType::References;
            }
            if n.kind() == "keyword_argument" {
                return RelationshipType::References;
            }
            if matches!(
                n.kind(),
                "jsx_opening_element" | "jsx_self_closing_element" | "jsx_closing_element"
            ) && n.child_by_field_name("name").is_some_and(contains)
            {
                return RelationshipType::Renders;
            }
            if matches!(
                n.kind(),
                "extends_clause" | "extends_type_clause" | "implements_clause" | "supertrait_list"
            ) {
                return RelationshipType::Inherits;
            }
            if (n.kind() == "class_definition"
                && n.child_by_field_name("superclasses").is_some_and(contains))
                || (n.kind() == "trait_item"
                    && n.child_by_field_name("bounds").is_some_and(contains))
                || (n.kind() == "impl_item" && n.child_by_field_name("trait").is_some_and(contains))
            {
                return RelationshipType::Inherits;
            }
            current = n.parent();
        }
        RelationshipType::References
    }

    /// The statement of `content` (the text of `path`) at `line` and UTF-16
    /// column `character`, as language servers count them. Without a grammar
    /// it is the line itself.
    pub fn at(&mut self, path: &Path, content: &str, line: usize, character: usize) -> Statement {
        let offset = self.offset(path, content, line, character);
        let parsed = self.tree(path, content);
        let fallback = Statement {
            span: LineSpan {
                start: line,
                end: line,
            },
            is_import: false,
        };
        let (Some((family, tree)), Some(offset)) =
            (parsed, offset)
        else {
            return fallback;
        };
        let root = tree.root_node();
        let end = (offset + 1).min(content.len());
        let node = root.descendant_for_byte_range(offset, end).unwrap_or(root);
        Statement {
            span: statement_span(*family, node),
            is_import: ancestor(node, |n| family.is_import(n)).is_some(),
        }
    }
}

/// Byte offset of `line` and UTF-16 column `character` in `content`.
pub fn byte_offset(content: &str, line: usize, character: usize) -> Option<usize> {
    let line_start = if line == 0 {
        0
    } else {
        content.match_indices('\n').nth(line - 1)?.0 + 1
    };
    Some(offset_in_line(content, line_start, character))
}

/// The byte offset of UTF-16 column `character` of the line that starts at
/// `line_start`; the end of the line when it is shorter.
fn offset_in_line(content: &str, line_start: usize, character: usize) -> usize {
    let text = &content[line_start..];
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= character || c == '\n' {
            return line_start + i;
        }
        units += c.len_utf16();
    }
    content.len()
}

/// `node` or its closest ancestor matching `pred`.
fn ancestor<'t>(node: Node<'t>, pred: impl Fn(Node) -> bool) -> Option<Node<'t>> {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if pred(n) {
            return Some(n);
        }
        cur = n.parent();
    }
    None
}

/// Last line a node covers; a node ending right after a newline does not
/// count the empty next line.
fn end_row(node: Node) -> usize {
    let (start, end) = (node.start_position(), node.end_position());
    if end.column == 0 && end.row > start.row {
        end.row - 1
    } else {
        end.row
    }
}

fn statement_span(family: Family, node: Node) -> LineSpan {
    let mut path = vec![node];
    let mut stmt = node;
    while let Some(parent) = stmt.parent() {
        if family.is_block_like(parent.kind()) {
            break;
        }
        stmt = parent;
        path.push(parent);
    }
    let start = stmt.start_position().row;
    let mut end = end_row(stmt);
    if let Some(body) = body_after(family, &path, node.end_byte()) {
        end = body.prev_sibling().map_or(start, end_row).clamp(start, end);
    }
    if end - start + 1 > MAX_STATEMENT_LINES {
        return LineSpan {
            start: node.start_position().row,
            end: end_row(node),
        };
    }
    LineSpan { start, end }
}

/// The first body starting after byte `after`, among the children and
/// grandchildren of the nodes on `path` (deepest first).
fn body_after<'t>(family: Family, path: &[Node<'t>], after: usize) -> Option<Node<'t>> {
    for n in path {
        let mut cursor = n.walk();
        for child in n.named_children(&mut cursor) {
            if child.start_byte() < after {
                continue;
            }
            if family.is_body(child.kind()) {
                return Some(child);
            }
            let mut inner = child.walk();
            if let Some(body) = child
                .named_children(&mut inner)
                .find(|gc| gc.start_byte() >= after && family.is_body(gc.kind()))
            {
                return Some(body);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relationships_follow_syntax_at_the_proven_reference_not_symbol_kind() {
        use crate::edges::style::RelationshipType::{Imports, Inherits, References, Renders};
        let cases = [
            ("a.tsx", "import { Base } from './base';", "Base", Imports),
            ("a.tsx", "class Child extends Base {}", "Base", Inherits),
            ("a.ts", "interface Child extends Base {}", "Base", Inherits),
            ("a.ts", "class Child implements Base {}", "Base", Inherits),
            (
                "a.tsx",
                "const v = <Alias value={Other} />;",
                "Alias",
                Renders,
            ),
            (
                "a.tsx",
                "const v = <Alias value={Other} />;",
                "Other",
                References,
            ),
            ("a.tsx", "const v = <UI.Button />;", "Button", Renders),
            ("a.py", "class Child(Base):\n    pass\n", "Base", Inherits),
            (
                "a.py",
                "class Child:\n    value = Base()\n",
                "Base",
                References,
            ),
            ("a.rs", "trait Child: Base {}", "Base", Inherits),
            ("a.rs", "impl Base for Child {}", "Base", Inherits),
            ("a.ts", "const value: Base = make();", "Base", References),
            (
                "a.ts",
                "class Child extends Generic<Other> {}",
                "Other",
                References,
            ),
            (
                "a.py",
                "class Child(Base, metaclass=Meta):\n    pass\n",
                "Meta",
                References,
            ),
            (
                "a.tsx",
                "// <Alias />\nconst value = 'Base';",
                "Alias",
                References,
            ),
        ];
        for (path, text, needle, expected) in cases {
            let offset = text.find(needle).unwrap();
            let character = text[..offset].encode_utf16().count();
            assert_eq!(
                StatementFinder::default().relationship_at(Path::new(path), text, 0, character),
                expected,
                "{text}: {needle}"
            );
        }
    }

    /// The statement at the first occurrence of `needle` in `content`.
    fn at(path: &str, content: &str, needle: &str) -> Statement {
        let offset = content
            .find(needle)
            .unwrap_or_else(|| panic!("{needle} not in source"));
        let line = content[..offset].matches('\n').count();
        let line_start = content[..offset].rfind('\n').map_or(0, |i| i + 1);
        let character = content[line_start..offset].encode_utf16().count();
        StatementFinder::default().at(Path::new(path), content, line, character)
    }

    fn span(start: usize, end: usize) -> LineSpan {
        LineSpan { start, end }
    }

    #[test]
    fn statements_in_bodies_and_at_top_level() {
        let src = "use crate::a::f;\n\nfn main() {\n    let x = f(1);\n    f(2);\n}\n";
        assert_eq!(
            at("a.rs", src, "f(1)"),
            Statement {
                span: span(3, 3),
                is_import: false
            }
        );
        assert_eq!(at("a.rs", src, "f(2)").span, span(4, 4));
        assert_eq!(
            at("a.rs", src, "f;"),
            Statement {
                span: span(0, 0),
                is_import: true
            }
        );
    }

    #[test]
    fn signatures_and_decorators_mark_only_the_header() {
        let ts = "export function greet(\n  u: User,\n) {\n  return u;\n}\n";
        assert_eq!(at("a.ts", ts, "User").span, span(0, 2));
        let py = "@helper\ndef run(version=VERSION):\n    return 1\n";
        assert_eq!(at("a.py", py, "helper").span, span(0, 1));
        assert_eq!(at("a.py", py, "VERSION").span, span(0, 1));
        let go = "package main\n\nfunc main() {\n\tif store.Ok() {\n\t\treturn\n\t}\n}\n";
        assert_eq!(at("a.go", go, "store").span, span(3, 3));
    }

    /// Java was read with the Go family, whose blocks Java does not have, so
    /// a statement grew to the whole class or file (TASK-154).
    #[test]
    fn java_statements_end_at_their_own_blocks() {
        let java = "import a.B;\n\nclass A {\n    int x =\n        B.f();\n    void m() {\n        B.g(\n            1);\n    }\n}\n";
        let field = at("A.java", java, "B.f");
        let call = at("A.java", java, "B.g");
        let import = at("A.java", java, "a.B");
        assert_eq!((field.span, field.is_import), (span(3, 4), false), "field");
        assert_eq!((call.span, call.is_import), (span(6, 7), false), "call");
        assert_eq!((import.span, import.is_import), (span(0, 0), true), "import");
        // A header stops before its body.
        let header = "class C\n    extends B {\n    void m(\n        B b) {\n        b.run();\n    }\n}\n";
        assert_eq!(at("C.java", header, "B {").span, span(0, 1), "class header");
        assert_eq!(at("C.java", header, "B b").span, span(2, 3), "method header");
        assert_eq!(at("C.java", header, "run").span, span(4, 4), "statement");
        let switch = "class S {\n    int f(int k) {\n        switch (k) {\n            case 1:\n                return B.one();\n        }\n        return 0;\n    }\n}\n";
        assert_eq!(at("S.java", switch, "B.one").span, span(4, 4), "switch case");
    }

    #[test]
    fn imports_are_flagged_per_language() {
        assert!(at("a.ts", "import { a } from './a';\n", "a }").is_import);
        assert!(at("a.ts", "export { a } from './a';\n", "a }").is_import);
        assert!(at("a.py", "from app import VERSION\n", "VERSION").is_import);
        assert!(at("a.go", "package m\n\nimport \"x/y\"\n", "x/y").is_import);
        assert!(!at("a.tsx", "const v = <Button />;\n", "Button").is_import);
    }

    #[test]
    fn long_statements_shrink_to_the_position_line() {
        let body = "  <div />\n".repeat(20);
        let src = format!("function A() {{\n  return (\n  <Button />\n{body}  );\n}}\n");
        assert_eq!(at("a.tsx", &src, "Button").span, span(2, 2));
    }

    #[test]
    fn utf16_columns_and_unknown_languages() {
        // `é` and `😀` take 1 and 2 UTF-16 units but 2 and 4 bytes.
        let src = "fn é() {}\nfn main() { let s = \"😀\"; target(); }\n";
        assert_eq!(byte_offset(src, 1, 26), Some(src.find("target").unwrap()));
        assert_eq!(byte_offset(src, 5, 0), None);
        let plain = StatementFinder::default().at(Path::new("notes.txt"), "a\nb\n", 1, 0);
        assert_eq!(
            plain,
            Statement {
                span: span(1, 1),
                is_import: false
            }
        );
    }

    #[test]
    fn a_tree_parsed_elsewhere_gives_the_same_answers_and_only_for_its_text() {
        let path = Path::new("lib.rs");
        let text = "use crate::a;\nfn b() {\n    a::c();\n}\nimpl T for S {}\n";
        let parsed = parse_tree(path, text).map(|(lang, tree)| (lang, Arc::new(tree)));
        let known = |hash| HashMap::from([(path.to_path_buf(), (hash, parsed.clone()))]);
        let mut own = StatementFinder::default();
        let mut borrowed = StatementFinder::with_known(known(super::super::local::hash_text(text)));
        for (line, character) in [(0, 11), (2, 7), (4, 5)] {
            assert_eq!(borrowed.at(path, text, line, character), own.at(path, text, line, character));
            assert_eq!(borrowed.relationship_at(path, text, line, character), own.relationship_at(path, text, line, character));
        }
        let tree = |finder: &StatementFinder| finder.trees[path].as_ref().map(|(_, tree)| Arc::as_ptr(tree));
        assert_eq!(tree(&borrowed), parsed.as_ref().map(|(_, tree)| Arc::as_ptr(tree)), "the known tree is used");
        let mut other = StatementFinder::with_known(known(0));
        other.at(path, text, 2, 7);
        assert_ne!(tree(&other), parsed.as_ref().map(|(_, tree)| Arc::as_ptr(tree)), "a tree of another text is not");
    }

    #[test]
    fn offsets_from_the_line_index_match_reading_from_the_start() {
        use crate::analysis::lsp::Position;
        let path = Path::new("x.ts");
        let text = "a\n\"😀\"; saluer();\n\nlast";
        let mut finder = StatementFinder::default();
        for (line, character) in [(0, 0), (0, 5), (1, 0), (1, 5), (1, 9), (2, 0), (3, 2), (3, 9), (4, 0)] {
            assert_eq!(finder.offset(path, text, line, character), byte_offset(text, line, character), "{line}:{character}");
        }
        let at = |character| Position { line: 1, character };
        let (line, start, end) = finder.name_span(path, text, at(6), at(12)).unwrap();
        let line_text = text.lines().nth(line).unwrap();
        assert_eq!(&line_text[start..end], "saluer", "UTF-16 columns after the emoji");
        assert_eq!(finder.name_span(path, text, at(6), Position { line: 2, character: 0 }), None, "a range over two lines");
    }
}

