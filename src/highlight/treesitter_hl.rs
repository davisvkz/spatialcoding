//! Syntax classes from tree-sitter highlight queries. The color of a class
//! comes from the palette of whoever paints it (`highlight::palette`).
//!
//! syntect ships no TypeScript grammar, so TS/TSX files came out uncolored.
//! The tree-sitter grammars compiled in for the CST panel (see
//! `analysis::cst`) bring highlight queries, which this module runs and turns
//! into the same `(Paint, text)` spans the canvas draws.

use std::path::Path;

use tree_sitter::{Query, QueryCursor, StreamingIterator};

use super::palette::{HighlightedLine, Paint, TokenClass as Class};
use crate::analysis::cst::CstLanguage;

/// Files larger than this are left to the fallback highlighter.
const MAX_BYTES: usize = 2 * 1024 * 1024;

impl Class {
    /// Class of a highlight capture name such as `keyword.control` or
    /// `function.method`. `None` leaves the span uncolored.
    fn of_capture(name: &str) -> Option<Class> {
        if matches!(name, "variable.builtin" | "variable.language") {
            return Some(Class::SelfValue);
        }
        if name.starts_with("function.macro") || name == "macro" {
            return Some(Class::Macro);
        }
        let head = name.split('.').next().unwrap_or(name);
        match head {
            // Generic captures that a later, more specific pattern paints over.
            "variable" | "punctuation" | "none" => Some(Class::Text),
            "keyword" | "operator" | "include" | "repeat" | "conditional" | "exception"
            | "storageclass" | "attribute" => Some(Class::Keyword),
            "function" | "tag" => Some(Class::Function),
            "constructor" | "type" | "namespace" | "module" => Some(Class::Type),
            "constant" => Some(Class::Constant),
            "property" | "field" => Some(Class::Field),
            "number" | "boolean" | "float" => Some(Class::Number),
            "label" => Some(Class::Lifetime),
            "string" | "escape" | "character" | "regex" => Some(Class::String),
            "comment" => Some(Class::Comment),
            _ => None,
        }
    }
}

/// Highlight query texts to try for a language, best first (see
/// [`crate::analysis::cst::LanguageSpec::highlights`]).
fn query_sources(lang: CstLanguage) -> Vec<String> {
    lang.spec().highlights.iter().map(|parts| parts.join("\n")).collect()
}

fn compile(lang: CstLanguage) -> Option<Query> {
    for source in query_sources(lang) {
        match Query::new(&lang.grammar(), &source) {
            Ok(query) => return Some(query),
            Err(e) => tracing::debug!(language = lang.name(), error = %e, "highlight query rejected"),
        }
    }
    tracing::warn!(language = lang.name(), "no usable highlight query");
    None
}

/// Runs the bundled highlight queries. Queries are compiled on first use.
#[derive(Default)]
pub struct TreeSitterHighlighter {
    queries: Vec<(CstLanguage, Option<Query>)>,
}

impl TreeSitterHighlighter {
    /// Colored lines of `content`, each ending with its `\n` like syntect's, or
    /// `None` when the file has no bundled grammar (or is too large).
    pub fn highlight(&mut self, path: &Path, content: &str) -> Option<Vec<HighlightedLine>> {
        let lang = CstLanguage::from_path(path)?;
        if content.len() > MAX_BYTES {
            return None;
        }
        if !self.queries.iter().any(|(l, _)| *l == lang) {
            self.queries.push((lang, compile(lang)));
        }
        let query = self.queries.iter().find(|(l, _)| *l == lang)?.1.as_ref()?;
        let tree = lang.parser()?.parse(content, None)?;

        let classes = classify(query, tree.root_node(), content.as_bytes());
        Some(into_lines(content, &classes))
    }
}

/// The class of every byte of `src`.
fn classify(query: &Query, root: tree_sitter::Node<'_>, src: &[u8]) -> Vec<Class> {
    let names = query.capture_names();
    let mut classes = vec![Class::Text; src.len()];
    let mut cursor = QueryCursor::new();
    let mut captures = cursor.captures(query, root, src);
    while let Some((m, index)) = captures.next() {
        let capture = m.captures()[*index];
        let name = names[capture.index as usize];
        if name.starts_with('_') {
            continue;
        }
        let node = capture.node;
        let range = (node.start_byte(), node.end_byte());
        // Highlight queries list generic patterns (`(identifier) @variable`)
        // before specific ones, so a later capture paints over an earlier one,
        // and narrower nodes, visited after their parents, over those.
        let Some(class) = Class::of_capture(name) else {
            continue;
        };
        if let Some(slice) = classes.get_mut(range.0..range.1.min(src.len())) {
            slice.fill(class);
        }
    }
    classes
}

/// Splits `content` into lines (keeping `\n`) and each line into runs of one
/// class.
fn into_lines(content: &str, classes: &[Class]) -> Vec<HighlightedLine> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        let mut spans: HighlightedLine = Vec::new();
        let mut run_start = 0;
        let bytes = line.as_bytes();
        for i in 1..=bytes.len() {
            let boundary = i == bytes.len()
                || (classes[offset + i] != classes[offset + run_start] && line.is_char_boundary(i));
            if boundary {
                spans.push((Paint::Class(classes[offset + run_start]), line[run_start..i].to_owned()));
                run_start = i;
            }
        }
        lines.push(spans);
        offset += line.len();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class_of(lines: &[HighlightedLine], text: &str) -> Option<Class> {
        lines.iter().flatten().find(|(_, t)| t.trim() == text).and_then(|(paint, _)| match paint {
            Paint::Class(class) => Some(*class),
            Paint::Fixed(_) => None,
        })
    }

    fn highlight(path: &str, content: &str) -> Option<Vec<HighlightedLine>> {
        TreeSitterHighlighter::default().highlight(Path::new(path), content)
    }

    #[test]
    fn typescript_spans_get_their_classes() {
        let src = "// note\nexport function compose(a: number) {\n  return 'x'\n}\n";
        let lines = highlight("compose.ts", src).expect("typescript is supported");
        assert_eq!(class_of(&lines, "export"), Some(Class::Keyword), "keyword");
        assert_eq!(class_of(&lines, "compose"), Some(Class::Function), "function");
        assert_eq!(class_of(&lines, "// note"), Some(Class::Comment), "comment");
        assert_eq!(class_of(&lines, "'x'"), Some(Class::String), "string");
    }

    /// A constant has a class of its own: GitHub Dark colors it apart from a
    /// type. JavaScript and Python say so for an upper-case name, Rust for a
    /// literal; TypeScript and Rust class an upper-case name as a type.
    #[test]
    fn a_constant_is_told_apart_from_a_type() {
        let js = highlight("a.js", "const MAX = 1\nnew Foo()\n").expect("javascript is supported");
        assert_eq!(class_of(&js, "MAX"), Some(Class::Constant));
        assert_eq!(class_of(&js, "Foo"), Some(Class::Type));
        let py = highlight("a.py", "MAX = 1\n").expect("python is supported");
        assert_eq!(class_of(&py, "MAX"), Some(Class::Constant));
        let rs = highlight("a.rs", "const N: u8 = 1;\n").expect("rust is supported");
        assert_eq!(class_of(&rs, "1"), Some(Class::Constant));
        assert_eq!(class_of(&rs, "u8"), Some(Class::Type));
    }

    #[test]
    fn rust_self_macros_and_fields_get_their_own_classes() {
        let src = "struct A { n: u8 }\nimpl A { fn f(&self) -> u8 { debug!(\"x\"); self.n } }\n";
        let lines = highlight("a.rs", src).expect("rust is supported");
        assert_eq!(class_of(&lines, "debug!"), Some(Class::Macro), "macro");
        assert_eq!(class_of(&lines, "self"), Some(Class::SelfValue), "self");
        assert_eq!(class_of(&lines, "A"), Some(Class::Type), "type");
    }

    #[test]
    fn text_and_line_structure_are_preserved() {
        let src = "fn main() {\n    let é = \"ü\";\n}\n// no newline at end";
        let lines = highlight("main.rs", src).expect("rust is supported");
        let joined: String = lines.iter().flatten().map(|(_, t)| t.as_str()).collect();
        assert_eq!(joined, src);
        assert_eq!(lines.len(), 4);
        assert!(lines[0].last().unwrap().1.ends_with('\n'));
    }

    #[test]
    fn every_bundled_grammar_has_a_working_query() {
        let samples = [
            ("a.rs", "fn a() {}"),
            ("a.ts", "const a: number = 1"),
            ("a.tsx", "const a = <div>x</div>"),
            ("a.js", "const a = 1"),
            ("a.py", "def a():\n    pass"),
            ("a.go", "package a\nfunc A() {}"),
            ("A.java", "class A { int a = 1; }"),
        ];
        for (path, src) in samples {
            let lines = highlight(path, src).unwrap_or_else(|| panic!("{path} not highlighted"));
            assert!(
                lines.iter().flatten().any(|(paint, _)| *paint != Paint::Class(Class::Text)),
                "{path} has no classed span"
            );
        }
    }

    /// JavaScript is tried with its JSX query and TypeScript on top of
    /// JavaScript's, each alone after; the first that compiles is used.
    #[test]
    fn each_language_tries_its_queries_best_first() {
        let js = tree_sitter_javascript::HIGHLIGHT_QUERY;
        let jsx = tree_sitter_javascript::JSX_HIGHLIGHT_QUERY;
        let ts = tree_sitter_typescript::HIGHLIGHTS_QUERY;
        let cases: [(CstLanguage, Vec<String>); 7] = [
            (CstLanguage::Rust, vec![tree_sitter_rust::HIGHLIGHTS_QUERY.into()]),
            (CstLanguage::TypeScript, vec![format!("{js}\n{ts}"), ts.into()]),
            (CstLanguage::Tsx, vec![format!("{js}\n{ts}"), ts.into()]),
            (CstLanguage::JavaScript, vec![format!("{js}\n{jsx}"), js.into()]),
            (CstLanguage::Python, vec![tree_sitter_python::HIGHLIGHTS_QUERY.into()]),
            (CstLanguage::Go, vec![tree_sitter_go::HIGHLIGHTS_QUERY.into()]),
            (CstLanguage::Java, vec![tree_sitter_java::HIGHLIGHTS_QUERY.into()]),
        ];
        for (language, sources) in cases {
            assert_eq!(query_sources(language), sources, "{}", language.name());
            // The best query compiles, so it is the one in use.
            assert!(Query::new(&language.grammar(), &sources[0]).is_ok(), "{}", language.name());
        }
    }

    #[test]
    fn unknown_extensions_are_left_to_the_fallback() {
        assert!(highlight("notes.txt", "hello").is_none());
    }
}

