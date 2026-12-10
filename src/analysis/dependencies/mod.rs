//! Dependencies between open files, from the language servers.
//!
//! For each open file the [`indexer`] asks its server for the document's
//! symbols and, for each top-level symbol or type member, for its references.
//! A reference in another open file becomes a link from the statement around
//! it ([`statements`]) to the symbol's definition.

pub mod indexer;
pub mod local;
mod statements;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::analysis::lsp::{Location, LspSymbol, Range, SymbolKind};
pub use statements::StatementFinder;
pub(crate) use statements::byte_offset;

/// Links drawn per symbol; a helper called everywhere would otherwise draw
/// dozens of edges.
pub const MAX_LINKS_PER_SYMBOL: usize = 20;

/// Lines `start..=end` of a file, 0-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineSpan {
    pub start: usize,
    pub end: usize,
}

impl LineSpan {
    /// The lines an LSP range covers; a range ending at column 0 of a line
    /// does not cover that line.
    pub fn of_range(range: Range) -> Self {
        let end = if range.end.character == 0 && range.end.line > range.start.line {
            range.end.line - 1
        } else {
            range.end.line
        };
        LineSpan {
            start: range.start.line,
            end,
        }
    }
}

/// One edge: the statement of `source` using a symbol, and the definition of
/// that symbol in `target`. Paths are the file nodes' paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyLink {
    pub evidence: LinkEvidence,
    pub relationship: crate::edges::style::RelationshipType,
    pub source: PathBuf,
    pub target: PathBuf,
    /// The symbol's kind, e.g. `fn` or `struct`.
    pub label: String,
    /// Kind of the picked symbol in `source` that contains `usage`; `None`
    /// when the usage is at file scope. Feeds the bi-color gradient.
    pub source_label: Option<String>,
    pub usage: LineSpan,
    pub definition: LineSpan,
    /// The symbol name's position: `(line, start_byte, end_byte)` within the
    /// target file's content.
    pub name_span: Option<(usize, usize, usize)>,
    /// Exact reference name in the source file, in line-relative UTF-8 bytes.
    pub source_name_span: Option<(usize, usize, usize)>,
    /// `Barrel` for an import that reaches a name through a re-exporting file,
    /// `ReExport` for the shortcut from the importer to where the name is
    /// really defined, `Direct` for the rest. Decided by the local analysis
    /// (`local::exports`), never from the text of a line.
    pub kind: crate::edges::edge_store::EdgeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEvidence {
    LocalSyntax,
    LanguageServer,
    /// A bare JS or TS import found under a source root of its package
    /// (`src`, `lib`, …) with no configuration that says so: a guess, kept
    /// apart so it can be told from a configured link and turned off.
    SourceRoot,
}

/// The symbols whose references become edges: every top-level symbol except
/// containers without a name of their own (rust-analyzer's `impl` blocks), and
/// the members of top-level types (methods, nested types, the variants of an
/// enum), never their fields or a function's locals.
pub fn pick_symbols(symbols: &[LspSymbol]) -> Vec<&LspSymbol> {
    let mut out = Vec::new();
    for symbol in symbols {
        if symbol.kind != SymbolKind::Other {
            out.push(symbol);
        }
        let has_members = !matches!(
            symbol.kind,
            SymbolKind::Function
                | SymbolKind::Method
                | SymbolKind::Constructor
                | SymbolKind::Variable
                | SymbolKind::Constant
        );
        if has_members {
            out.extend(
                symbol
                    .children
                    .iter()
                    .filter(|c| !matches!(c.kind, SymbolKind::Field | SymbolKind::Other)),
            );
        }
    }
    out
}

/// Resolves server-reported paths to open node paths without filesystem I/O.
#[derive(Clone, Default)]
pub(crate) struct OpenFilePaths(HashMap<PathBuf, PathBuf>);

impl OpenFilePaths {
    pub(crate) fn new<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut by_path = HashMap::new();
        for path in paths {
            if let Ok(canonical) = path.canonicalize()
                && canonical != path
                && by_path.get(&canonical).is_none_or(|alias: &PathBuf| {
                    alias != &canonical && path < alias.as_path()
                })
            {
                by_path.insert(canonical, path.to_path_buf());
            }
            // An exact path always wins over an alias for that path.
            by_path.insert(path.to_path_buf(), path.to_path_buf());
        }
        Self(by_path)
    }

    pub(crate) fn get(&self, path: &Path) -> Option<&Path> {
        self.0.get(path).map(PathBuf::as_path)
    }
}

/// The files of the project folder, open on the canvas or not, as the file
/// tree lists them. Local resolution looks its targets up here, so an import
/// of a file that is not open still resolves (and a module that exists on
/// disk is not reported missing); only links whose two ends are open are drawn.
#[derive(Debug, Default)]
pub struct WorkspaceIndex {
    files: HashSet<PathBuf>,
    by_dir: HashMap<PathBuf, Vec<PathBuf>>,
}

impl WorkspaceIndex {
    pub fn new(paths: &[PathBuf]) -> Self {
        let mut by_dir: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for path in paths {
            if let Some(dir) = path.parent() {
                by_dir.entry(dir.to_path_buf()).or_default().push(path.clone());
            }
        }
        Self { files: paths.iter().cloned().collect(), by_dir }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.files.contains(path)
    }

    /// The files called `name`, nearest the folder root first.
    pub fn named(&self, name: &str) -> Vec<&PathBuf> {
        let mut found: Vec<&PathBuf> = self.files.iter().filter(|p| p.file_name().is_some_and(|n| n == name)).collect();
        found.sort_by(|a, b| (a.components().count(), *a).cmp(&(b.components().count(), *b)));
        found
    }

    /// The files directly in `dir`.
    pub fn in_dir(&self, dir: &Path) -> &[PathBuf] {
        self.by_dir.get(dir).map_or(&[], Vec::as_slice)
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

/// The open paths and current content, including canonical-path aliases.
pub struct OpenFiles<'a> {
    texts: HashMap<&'a Path, &'a str>,
    paths: Cow<'a, OpenFilePaths>,
    /// The other files of the folder, when known.
    index: Option<&'a WorkspaceIndex>,
}

impl<'a> OpenFiles<'a> {
    /// `files` are `(node path, content)` pairs.
    pub fn new(files: impl IntoIterator<Item = (&'a Path, &'a str)>) -> Self {
        let texts: HashMap<_, _> = files.into_iter().collect();
        let paths = OpenFilePaths::new(texts.keys().copied());
        Self { texts, paths: Cow::Owned(paths), index: None }
    }

    pub(crate) fn using_paths(
        files: impl IntoIterator<Item = (&'a Path, &'a str)>,
        paths: &'a OpenFilePaths,
    ) -> Self {
        Self { texts: files.into_iter().collect(), paths: Cow::Borrowed(paths), index: None }
    }

    /// Also resolves to the files of the folder in `index`, not only to the
    /// open ones. They are targets only: links still start in open files.
    pub fn with_index(mut self, index: &'a WorkspaceIndex) -> Self {
        self.index = Some(index);
        self
    }

    /// Whether the folder's files are known, so that a path that is not in
    /// them is known not to exist.
    pub(crate) fn has_index(&self) -> bool {
        self.index.is_some()
    }

    /// The folder's files called `name` that are not open, nearest the root first.
    pub(crate) fn indexed_named(&self, name: &str) -> Vec<PathBuf> {
        self.index.map(|index| index.named(name).into_iter().cloned().collect()).unwrap_or_default()
    }

    /// Whether `path` is a file of the folder that is not open.
    pub(crate) fn is_indexed(&self, path: &Path) -> bool {
        self.index.is_some_and(|index| index.contains(path))
    }

    /// The files directly in `dir`: open ones and the folder's.
    pub(crate) fn files_in_dir(&self, dir: &Path) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.texts.keys().filter(|p| p.parent() == Some(dir)).map(|p| p.to_path_buf()).collect();
        if let Some(index) = self.index {
            for path in index.in_dir(dir) {
                if !files.contains(path) {
                    files.push(path.clone());
                }
            }
        }
        files
    }

    /// The node path and content of the open file at `path`.
    pub fn get(&self, path: &Path) -> Option<(&'a Path, &'a str)> {
        let (path, text) = self.texts.get_key_value(self.paths.get(path)?)?;
        Some((*path, *text))
    }

    pub(crate) fn contains_path(&self, path: &Path) -> bool {
        self.texts.contains_key(path)
    }

    /// Node paths once each, excluding canonical-path aliases.
    pub fn iter(&self) -> impl Iterator<Item = (&'a Path, &'a str)> + '_ {
        self.texts.iter().map(|(&path, &text)| (path, text))
    }
}

/// Usage statements of one symbol defined in `target`, from its references:
/// `(source node path, statement lines)`, at most [`MAX_LINKS_PER_SYMBOL`].
/// References in `target` itself or in files that are not open are ignored. A
/// reference inside an import counts only when the file has no other one.
pub fn usages(
    target: &Path,
    locations: &[Location],
    open: &OpenFiles,
    finder: &mut StatementFinder,
) -> Vec<(PathBuf, LineSpan)> {
    usage_occurrences(target, locations, open, finder, Uses::OtherFiles).into_iter()
        .map(|usage| (usage.source, usage.span)).collect()
}

pub(crate) struct UsageOccurrence {
    pub source: PathBuf,
    pub span: LineSpan,
    pub range: Range,
}

/// Which references of a symbol become usages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Uses {
    /// Those in other files only: the dependencies between files.
    OtherFiles,
    /// Those in other files and, kept apart, those in the symbol's own file
    /// outside its definition (these lines): a construct can use another of
    /// its file, and the relations between constructs need that
    /// (decision-207). A reference inside the definition is the declaration
    /// itself or a recursive use, never a use by another construct.
    WithOwnFile(LineSpan),
}

/// Keep the first exact LSP reference range for each linked statement instead
/// of guessing where the referenced name occurs in that statement's text.
pub(crate) fn usage_occurrences(
    target: &Path,
    locations: &[Location],
    open: &OpenFiles,
    finder: &mut StatementFinder,
    uses: Uses,
) -> Vec<UsageOccurrence> {
    usage_occurrences_up_to(target, locations, open, finder, MAX_LINKS_PER_SYMBOL, uses)
}

/// [`usage_occurrences`] with the most of them to keep given. With
/// [`Uses::WithOwnFile`] the uses in `target` itself are counted apart, up to
/// `most` of their own, so they never push a use in another file out.
pub(crate) fn usage_occurrences_up_to(
    target: &Path,
    locations: &[Location],
    open: &OpenFiles,
    finder: &mut StatementFinder,
    most: usize,
    uses: Uses,
) -> Vec<UsageOccurrence> {
    let mut sorted: Vec<&Location> = locations.iter().collect();
    sorted.sort();
    // (source, span, is_import), in reference order per file
    let mut found: Vec<(&Path, LineSpan, bool, Range)> = Vec::new();
    for loc in sorted {
        let Some((source, content)) = open.get(&loc.path) else {
            continue;
        };
        if source == target {
            match uses {
                Uses::OtherFiles => continue,
                Uses::WithOwnFile(definition) if (definition.start..=definition.end).contains(&loc.range.start.line) => continue,
                Uses::WithOwnFile(_) => {}
            }
        }
        let stmt = finder.at(source, content, loc.range.start.line, loc.range.start.character);
        if !found.iter().any(|(s, span, _, _)| *s == source && *span == stmt.span) {
            found.push((source, stmt.span, stmt.is_import, loc.range));
        }
    }
    let uses_outside_imports = |source: &Path| found.iter().any(|(s, _, imp, _)| *s == source && !imp);
    let kept = |own: bool| {
        found
            .iter()
            .filter(move |(source, _, _, _)| (*source == target) == own)
            .filter(|(source, _, is_import, _)| !is_import || !uses_outside_imports(source))
            .take(most)
    };
    kept(false)
        .chain(kept(true))
        .map(|(source, span, _, range)| UsageOccurrence { source: source.to_path_buf(), span: *span, range: *range })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::lsp::Position;

    fn range(line: usize, character: usize) -> Range {
        Range {
            start: Position { line, character },
            end: Position { line, character: character + 1 },
        }
    }

    fn symbol(name: &str, kind: SymbolKind, children: Vec<LspSymbol>) -> LspSymbol {
        LspSymbol {
            name: name.into(),
            detail: None,
            kind,
            range: range(0, 0),
            selection_range: range(0, 0),
            children,
        }
    }

    #[test]
    fn picks_top_level_symbols_and_type_members() {
        let symbols = vec![
            symbol("Client", SymbolKind::Struct, vec![symbol("server", SymbolKind::Field, vec![])]),
            symbol(
                "impl Client",
                SymbolKind::Other,
                vec![symbol("new", SymbolKind::Method, vec![]), symbol("greet", SymbolKind::Method, vec![])],
            ),
            symbol("run", SymbolKind::Function, vec![symbol("local", SymbolKind::Variable, vec![])]),
            symbol("Kind", SymbolKind::Enum, vec![symbol("A", SymbolKind::EnumMember, vec![])]),
        ];
        let names: Vec<&str> = pick_symbols(&symbols).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Client", "new", "greet", "run", "Kind", "A"], "a variant is picked, a field is not");
        // LSP's EnumMember (22) is a variant; its Property and Field are fields.
        assert_eq!(SymbolKind::from_lsp(22), SymbolKind::EnumMember);
        assert_eq!((SymbolKind::from_lsp(7), SymbolKind::from_lsp(8)), (SymbolKind::Field, SymbolKind::Field));
        assert_eq!(SymbolKind::EnumMember.label(), "variant");
    }

    #[test]
    fn line_span_of_a_range_skips_a_trailing_line_start() {
        let r = |sl, sc, el, ec| Range {
            start: Position { line: sl, character: sc },
            end: Position { line: el, character: ec },
        };
        assert_eq!(LineSpan::of_range(r(2, 0, 5, 1)), LineSpan { start: 2, end: 5 });
        assert_eq!(LineSpan::of_range(r(2, 0, 5, 0)), LineSpan { start: 2, end: 4 });
        assert_eq!(LineSpan::of_range(r(3, 4, 3, 0)), LineSpan { start: 3, end: 3 });
    }

    #[test]
    fn usages_keep_other_open_files_and_drop_imports_with_other_uses() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let (math, app, unused, closed) = (
            root.join("math.ts"),
            root.join("app.ts"),
            root.join("unused.ts"),
            root.join("closed.ts"),
        );
        let app_text = "import { add } from './math';\n\nadd(1, 2);\nconst x = add(\n  3, add(4, 5));\n";
        let contents = [
            (math.as_path(), "export function add() {}\n"),
            (app.as_path(), app_text),
            (unused.as_path(), "import { add } from './math';\n"),
        ];
        let open = OpenFiles::new(contents);
        let loc = |path: &Path, line, character| Location {
            path: path.to_path_buf(),
            range: range(line, character),
        };
        let locations = [
            loc(&math, 0, 16), // the declaration
            loc(&app, 0, 9),   // the import, dropped: app.ts uses add
            loc(&app, 2, 0),
            loc(&app, 3, 10),
            loc(&app, 4, 5), // same statement as line 3
            loc(&unused, 0, 9),
            loc(&closed, 0, 0),
        ];
        let span = |start, end| LineSpan { start, end };
        assert_eq!(
            usages(&math, &locations, &open, &mut StatementFinder::default()),
            [(app.clone(), span(2, 2)), (app.clone(), span(3, 4)), (unused.clone(), span(0, 0))]
        );
    }

    #[test]
    fn usages_are_capped_per_symbol() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, app) = (dir.path().join("lib.rs"), dir.path().join("app.rs"));
        let app_text = "fn main() {\n".to_string() + &"    f();\n".repeat(30) + "}\n";
        let open = OpenFiles::new([(lib.as_path(), "pub fn f() {}\n"), (app.as_path(), app_text.as_str())]);
        let locations: Vec<Location> = (1..=30)
            .map(|line| Location {
                path: app.clone(),
                range: range(line, 4),
            })
            .collect();
        let found = usages(&lib, &locations, &open, &mut StatementFinder::default());
        assert_eq!(found.len(), MAX_LINKS_PER_SYMBOL);
    }

    #[test]
    fn uses_in_the_own_file_are_kept_when_asked_and_capped_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (lib, app) = (dir.path().join("lib.rs"), dir.path().join("app.rs"));
        let calls = "    f();\n".repeat(30);
        let lib_text = "pub fn f() {}\nfn g() {\n".to_string() + &calls + "}\n";
        let app_text = "fn main() {\n".to_string() + &calls + "}\n";
        let open = OpenFiles::new([(lib.as_path(), lib_text.as_str()), (app.as_path(), app_text.as_str())]);
        // 30 uses in lib.rs itself (lines 2..=31), then 30 in app.rs: the
        // own file's come first in the sorted order.
        let mut locations: Vec<Location> = (2..=31).map(|line| Location { path: lib.clone(), range: range(line, 4) }).collect();
        locations.extend((1..=30).map(|line| Location { path: app.clone(), range: range(line, 4) }));
        let mut finder = StatementFinder::default();
        let others = usage_occurrences(&lib, &locations, &open, &mut finder, Uses::OtherFiles);
        assert!(others.iter().all(|usage| usage.source == app));
        assert_eq!(others.len(), MAX_LINKS_PER_SYMBOL);
        // f() is line 0: the reference there is its declaration.
        locations.push(Location { path: lib.clone(), range: range(0, 7) });
        let both = usage_occurrences(&lib, &locations, &open, &mut finder, Uses::WithOwnFile(LineSpan { start: 0, end: 0 }));
        assert!(both.iter().all(|usage| usage.span.start != 0), "the declaration is no use");
        let own = both.iter().filter(|usage| usage.source == lib).count();
        assert_eq!((both.len() - own, own), (MAX_LINKS_PER_SYMBOL, MAX_LINKS_PER_SYMBOL), "the own file's uses never push app.rs out");
    }
}
