//! A diff by construct instead of by line.
//!
//! A line diff says which lines changed; this says which *scopes* changed:
//! "`TSeq::choose` was modified, +8 −3", where `TSeq::choose` lives on the
//! map. The constructs of each changed file are read at the base and at the
//! compared revision and matched by their key:
//!
//! - a key only in the new side is **added**;
//! - a key in both whose own text differs is **modified**;
//! - a key only in the base is **removed**.
//!
//! What is listed are the *leaves* of the change: a container whose only
//! difference is inside one of its constructs is not listed itself, it only
//! counts what is in it. A change of name is a removal and an addition.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use similar::{ChangeTag, TextDiff};

use super::history;
use super::repo::GitRepo;
use crate::analysis::scopes;
use crate::model::{Access, Construct, ConstructKey, ConstructKind};

/// What happened to a scope between the base and the compared side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChangeState {
    Added,
    Modified,
    Removed,
}

impl ChangeState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Modified => "modified",
            Self::Removed => "removed",
        }
    }
}

/// One changed scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeChange {
    pub key: ConstructKey,
    /// The file, from the repository root, with `/`.
    pub file: String,
    pub kind: ConstructKind,
    pub access: Access,
    pub name: String,
    pub state: ChangeState,
    /// Lines of the scope added and removed.
    pub added: usize,
    pub removed: usize,
    /// The line it is declared on in the compared side (in the base for a
    /// removed one), 0-based.
    pub line: usize,
    /// Its declaration changed: what comes before its body.
    pub signature: bool,
    /// Its body changed (or it has none and its text did).
    pub body: bool,
    /// Its text at the base; `None` for an added scope.
    pub before: Option<String>,
    /// Its text now; `None` for a removed scope.
    pub after: Option<String>,
}

/// The structural diff of two sides.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StructuralDiff {
    /// The base, as it was asked for (a hash, a ref).
    pub base: String,
    /// Sorted by file, then by where the scope is.
    pub changes: Vec<ScopeChange>,
    /// Files that changed and could not be read as code (binary, too large,
    /// no grammar): they are counted apart and have no scope.
    pub unread: Vec<String>,
}

impl StructuralDiff {
    /// The files with at least one changed scope.
    pub fn files(&self) -> usize {
        self.changes.iter().map(|change| change.file.as_str()).collect::<BTreeSet<_>>().len()
    }

    /// `16 changed scopes · 5 files`.
    pub fn summary(&self) -> String {
        summary_of(self.changes.len(), self.files())
    }

    pub fn get(&self, key: &ConstructKey) -> Option<&ScopeChange> {
        self.changes.iter().find(|change| &change.key == key)
    }
}

pub fn summary_of(scopes: usize, files: usize) -> String {
    let plural = |count: usize, one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
    format!("{} \u{b7} {}", plural(scopes, "changed scope", "changed scopes"), plural(files, "file", "files"))
}

/// Which changes the Kind filter keeps.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    #[default]
    All,
    /// A declaration changed: a name, parameters, a type, a visibility.
    Signatures,
    /// A body changed, or a scope was added or removed.
    Structures,
}

/// Which changes the Access filter keeps.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AccessFilter {
    #[default]
    All,
    Public,
    /// Everything that is not public: private, crate-public, or of a language
    /// or position with no visibility.
    PackagePrivate,
}

impl ScopeChange {
    pub fn passes(&self, kind: KindFilter, access: AccessFilter) -> bool {
        let kind_ok = match kind {
            KindFilter::All => true,
            KindFilter::Signatures => self.signature,
            KindFilter::Structures => self.body,
        };
        let access_ok = match access {
            AccessFilter::All => true,
            AccessFilter::Public => self.access == Access::Public,
            AccessFilter::PackagePrivate => self.access != Access::Public,
        };
        kind_ok && access_ok
    }
}

/// The text of a construct as it is compared. With white space ignored,
/// every blank inside a line and every blank line is dropped, as `git diff
/// -w` does: `f( x )` and `f(x)` are the same line.
fn normalized(text: &str, ignore_whitespace: bool) -> String {
    if !ignore_whitespace {
        return text.to_owned();
    }
    text.lines()
        .map(|line| line.chars().filter(|c| !c.is_whitespace()).collect::<String>())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Lines added and removed between two texts of a scope.
pub fn line_counts(before: &str, after: &str, ignore_whitespace: bool) -> (usize, usize) {
    let (before, after) = (normalized(before, ignore_whitespace), normalized(after, ignore_whitespace));
    let diff = TextDiff::from_lines(&before, &after);
    let count = |tag| diff.iter_all_changes().filter(|change| change.tag() == tag).count();
    (count(ChangeTag::Insert), count(ChangeTag::Delete))
}

/// A construct that is a scope of its own: not a `{header}` or `{footer}`
/// row, which belong to their container.
fn is_scope(construct: &Construct) -> bool {
    !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer | ConstructKind::File | ConstructKind::Directory)
}

/// Where a construct's declaration ends in its own text: the end of its
/// `{header}` row when it has one, else its first `{` or `;`, else its end.
fn signature_end(construct: &Construct, all: &[Construct], text: &str) -> usize {
    let header = all.iter().find(|other| other.kind == ConstructKind::Header && other.parent.as_ref() == Some(&construct.key));
    if let Some(header) = header {
        return header.byte_range.end.saturating_sub(construct.byte_range.start).min(text.len());
    }
    text.find(['{', ';']).map_or(text.len(), |at| at + 1)
}

/// The changed scopes of one file from its text at the base (`None`: the
/// file is new) and its text now (`None`: the file is gone). `relative` is
/// the file's path from the repository root.
pub fn compare_texts(relative: &Path, before: Option<&str>, after: Option<&str>, ignore_whitespace: bool) -> Vec<ScopeChange> {
    let old = before.map(|text| scopes::extract(relative, text)).unwrap_or_default();
    let new = after.map(|text| scopes::extract(relative, text)).unwrap_or_default();
    let text_of = |construct: &Construct, source: &str| source.get(construct.byte_range.clone()).unwrap_or_default().to_owned();
    let old_by_key: BTreeMap<&str, &Construct> = old.iter().filter(|c| is_scope(c)).map(|c| (c.key.as_str(), c)).collect();
    let new_by_key: BTreeMap<&str, &Construct> = new.iter().filter(|c| is_scope(c)).map(|c| (c.key.as_str(), c)).collect();
    let file = relative.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
    let (old_source, new_source) = (before.unwrap_or(""), after.unwrap_or(""));

    // Every scope whose own text differs, by state.
    let mut touched: BTreeMap<&str, ChangeState> = BTreeMap::new();
    for (key, construct) in &new_by_key {
        match old_by_key.get(key) {
            None => {
                touched.insert(key, ChangeState::Added);
            }
            Some(before) => {
                if normalized(&text_of(before, old_source), ignore_whitespace) != normalized(&text_of(construct, new_source), ignore_whitespace) {
                    touched.insert(key, ChangeState::Modified);
                }
            }
        }
    }
    for key in old_by_key.keys() {
        if !new_by_key.contains_key(key) {
            touched.insert(key, ChangeState::Removed);
        }
    }

    // The leaves: a touched scope none of whose scopes is touched the same
    // way. An added container stands for what is in it; a modified container
    // is listed only when the change is its own (its declaration, a line of
    // its body that is in no scope).
    let has_touched_child = |key: &str, all: &BTreeMap<&str, &Construct>, state: ChangeState| {
        all.values().any(|other| {
            other.parent.as_ref().is_some_and(|parent| parent.as_str() == key)
                && touched.get(other.key.as_str()).is_some_and(|found| state != ChangeState::Modified || *found == ChangeState::Modified || *found == ChangeState::Added || *found == ChangeState::Removed)
        })
    };
    let under_same = |construct: &Construct, state: ChangeState| {
        // Inside a scope that was added or removed as a whole.
        state != ChangeState::Modified && construct.parent.as_ref().is_some_and(|parent| touched.get(parent.as_str()) == Some(&state))
    };

    let mut changes = Vec::new();
    for (key, state) in &touched {
        let (construct, all, source) = match state {
            ChangeState::Removed => (old_by_key[key], &old, old_source),
            _ => (new_by_key[key], &new, new_source),
        };
        if under_same(construct, *state) {
            continue;
        }
        let before_text = old_by_key.get(key).map(|c| text_of(c, old_source));
        let after_text = new_by_key.get(key).map(|c| text_of(c, new_source));
        let (signature, body) = match (&before_text, &after_text, old_by_key.get(key)) {
            (Some(before), Some(after), Some(old_construct)) => {
                let (old_end, new_end) = (signature_end(old_construct, &old, before), signature_end(construct, &new, after));
                let part = |text: &str, range: std::ops::Range<usize>| normalized(text.get(range).unwrap_or_default(), ignore_whitespace);
                // Doc comments and attributes come before the declaration and
                // are part of it for this purpose.
                let signature = part(before, 0..old_end) != part(after, 0..new_end);
                let own_body = part(before, old_end..before.len()) != part(after, new_end..after.len());
                (signature, own_body)
            }
            _ => (true, true),
        };
        if *state == ChangeState::Modified {
            // A container whose difference is all inside its scopes is not a leaf.
            let by_key = &new_by_key;
            if has_touched_child(key, by_key, *state) && !signature && !own_lines_changed(construct, &new, old_by_key.get(key).copied(), &old, new_source, old_source, ignore_whitespace) {
                continue;
            }
        }
        let (added, removed) = line_counts(before_text.as_deref().unwrap_or(""), after_text.as_deref().unwrap_or(""), ignore_whitespace);
        let _ = (all, source);
        changes.push(ScopeChange {
            key: construct.key.clone(),
            file: file.clone(),
            kind: construct.kind,
            access: construct.access,
            name: if construct.name.is_empty() { construct.kind.label().to_owned() } else { construct.name.clone() },
            state: *state,
            added,
            removed,
            line: construct.decl_line,
            signature,
            body,
            before: before_text,
            after: after_text,
        });
    }
    changes.sort_by(|a, b| a.line.cmp(&b.line).then(a.key.as_str().cmp(b.key.as_str())));
    changes
}

/// Whether the lines of a container that are in none of its scopes changed:
/// its text with the text of every scope inside it cut out.
fn own_lines_changed(new: &Construct, new_all: &[Construct], old: Option<&Construct>, old_all: &[Construct], new_source: &str, old_source: &str, ignore_whitespace: bool) -> bool {
    let own = |construct: &Construct, all: &[Construct], source: &str| {
        let mut text = String::new();
        let mut at = construct.byte_range.start;
        let mut children: Vec<&Construct> =
            all.iter().filter(|other| other.parent.as_ref() == Some(&construct.key) && is_scope(other)).collect();
        children.sort_by_key(|child| child.byte_range.start);
        for child in children {
            text.push_str(source.get(at..child.byte_range.start.max(at)).unwrap_or_default());
            at = child.byte_range.end.max(at);
        }
        text.push_str(source.get(at..construct.byte_range.end.max(at)).unwrap_or_default());
        // What is left between two scopes that were cut out is indentation,
        // line breaks and the plain comments written above a scope, which
        // are about that scope and say nothing of the container: neither
        // blanks nor comment lines count here.
        let _ = ignore_whitespace;
        let code: Vec<&str> = text.lines().filter(|line| !is_comment_line(line)).collect();
        normalized(&code.join("\n"), true)
    };
    match old {
        Some(old) => own(new, new_all, new_source) != own(old, old_all, old_source),
        None => true,
    }
}

/// A line that is only a comment: `// …` or, outside Rust's attributes,
/// `# …`.
fn is_comment_line(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("//") || (line.starts_with('#') && !line.starts_with("#[") && !line.starts_with("#!"))
}

/// What a side of the comparison is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Side {
    /// A commit, a tag, a branch.
    Revision(String),
    /// The files as they are on disk.
    WorkingTree,
}

/// The structural diff of the repository between `base` and `to`. Only files
/// with a grammar are read as code; the others are listed in `unread`.
pub fn compare(repo: &GitRepo, base: &str, to: &Side, ignore_whitespace: bool) -> Result<StructuralDiff, String> {
    let root = repo.root().to_path_buf();
    let changed: Vec<PathBuf> = match to {
        Side::Revision(revision) => history::changed_between(repo, base, revision)?.into_iter().map(|(path, _)| path).collect(),
        Side::WorkingTree => {
            let mut paths: Vec<PathBuf> = repo.changed_entries()?.into_iter().map(|(path, _)| path).collect();
            // Against a base that is not HEAD, the committed changes count too.
            paths.extend(history::changed_between(repo, base, "HEAD").unwrap_or_default().into_iter().map(|(path, _)| path));
            paths.sort();
            paths.dedup();
            paths
        }
    };
    let code: Vec<PathBuf> = changed.iter().filter(|path| crate::analysis::cst::CstLanguage::from_path(path).is_some()).cloned().collect();
    let relative = |path: &Path| path.strip_prefix(&root).unwrap_or(path).iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join("/");
    let mut diff = StructuralDiff { base: base.to_owned(), ..Default::default() };
    diff.unread = changed.iter().filter(|path| !code.contains(path)).map(|path| relative(path)).collect();
    // The blobs of one side are read in one go; a file that cannot be read
    // on either side (binary, too large) is skipped, not fatal.
    let read = |revision: &str, paths: &[PathBuf]| -> BTreeMap<PathBuf, String> {
        match repo.baseline(revision, paths) {
            Ok((_, files)) => files,
            Err(_) => paths.iter().filter_map(|path| repo.baseline(revision, std::slice::from_ref(path)).ok().and_then(|(_, mut files)| files.remove(path).map(|text| (path.clone(), text)))).collect(),
        }
    };
    let before = read(base, &code);
    let after: BTreeMap<PathBuf, String> = match to {
        Side::Revision(revision) => read(revision, &code),
        Side::WorkingTree => code.iter().filter_map(|path| std::fs::read_to_string(path).ok().map(|text| (path.clone(), text))).collect(),
    };
    for path in &code {
        let (old, new) = (before.get(path), after.get(path));
        if old.is_none() && new.is_none() {
            diff.unread.push(relative(path));
            continue;
        }
        let file = PathBuf::from(relative(path));
        diff.changes.extend(compare_texts(&file, old.map(String::as_str), new.map(String::as_str), ignore_whitespace));
    }
    diff.changes.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)).then(a.key.as_str().cmp(b.key.as_str())));
    diff.unread.sort();
    diff.unread.dedup();
    Ok(diff)
}

/// A chain of changed scopes, each using the next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trail {
    pub steps: Vec<ConstructKey>,
    /// How far from its story's main line the trail branches off: 0 for the
    /// main line itself.
    pub lane: usize,
}

impl Trail {
    /// `a() → b() → c()`, by the last segment of each key.
    pub fn text(&self) -> String {
        self.steps.iter().map(|key| key.as_str().rsplit("::").next().unwrap_or(key.as_str()).to_owned()).collect::<Vec<_>>().join(" \u{2192} ")
    }
}

/// The story traces of a change: the chains of use among the changed scopes.
/// `uses` are the relations of the map as (user, used); only the ones between
/// two changed scopes count. A story starts at a changed scope no other
/// changed scope uses and follows what it uses; where a scope uses several,
/// the first is the main line and the others branch off into lanes of their
/// own. A changed scope that neither uses nor is used by another is in no
/// trail. Each scope is visited once, so a cycle ends where it closes.
pub fn story_traces(changed: &[ConstructKey], uses: &[(ConstructKey, ConstructKey)]) -> Vec<Trail> {
    let set: HashSet<&ConstructKey> = changed.iter().collect();
    let mut next: BTreeMap<&ConstructKey, Vec<&ConstructKey>> = BTreeMap::new();
    let mut used: HashSet<&ConstructKey> = HashSet::new();
    for (from, to) in uses {
        if from != to && set.contains(from) && set.contains(to) {
            let list = next.entry(from).or_default();
            if !list.contains(&to) {
                list.push(to);
            }
            used.insert(to);
        }
    }
    for list in next.values_mut() {
        list.sort();
    }
    let mut trails: Vec<Trail> = Vec::new();
    let mut seen: HashSet<&ConstructKey> = HashSet::new();
    // Roots in the order the changes are listed; then anything left (a cycle).
    let roots: Vec<&ConstructKey> = changed.iter().filter(|key| next.contains_key(key) && !used.contains(key)).collect();
    let rest: Vec<&ConstructKey> = changed.iter().filter(|key| next.contains_key(key)).collect();
    for root in roots.into_iter().chain(rest) {
        if seen.contains(root) {
            continue;
        }
        // (where the trail starts, the step it branches from, its lane)
        let mut pending: Vec<(&ConstructKey, Option<&ConstructKey>, usize)> = vec![(root, None, 0)];
        while let Some((start, from, lane)) = pending.pop() {
            if seen.contains(start) {
                continue;
            }
            let mut steps: Vec<ConstructKey> = from.into_iter().cloned().collect();
            let mut at = start;
            loop {
                seen.insert(at);
                steps.push(at.clone());
                let mut following = next.get(at).into_iter().flatten().filter(|to| !seen.contains(*to));
                let Some(main) = following.next() else { break };
                for (offshoot, branch) in following.enumerate() {
                    pending.push((branch, Some(at), lane + offshoot + 1));
                }
                at = main;
            }
            if steps.len() > 1 {
                trails.push(Trail { steps, lane });
            }
        }
    }
    trails
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(before: Option<&str>, after: Option<&str>) -> Vec<(String, ChangeState, usize, usize)> {
        compare_texts(Path::new("src/lib.rs"), before, after, false).into_iter().map(|c| (c.key.to_string(), c.state, c.added, c.removed)).collect()
    }

    const BASE: &str = "pub struct Seq { n: u8 }\n\nimpl Seq {\n    /// Picks one.\n    fn choose(self, other: Seq) -> Seq {\n        let (a, b) = (self, other);\n        a\n    }\n\n    fn keep(&self) -> u8 {\n        self.n\n    }\n}\n\nfn helper() {}\n";

    #[test]
    fn a_changed_body_is_one_modified_scope_with_its_line_counts() {
        let after = BASE.replace("        let (a, b) = (self, other);\n", "        let (mut a, mut b) = (self, other);\n        a.n += 1;\n        b.n += 1;\n");
        assert_eq!(changes(Some(BASE), Some(&after)), [("src/lib.rs::impl Seq::choose()".to_owned(), ChangeState::Modified, 3, 1)], "the impl that holds it is not listed");
        let change = &compare_texts(Path::new("src/lib.rs"), Some(BASE), Some(&after), false)[0];
        assert!(change.body && !change.signature);
        assert!(change.before.as_deref().unwrap().contains("let (a, b)") && change.after.as_deref().unwrap().contains("let (mut a, mut b)"));
        assert_eq!((change.name.as_str(), change.kind, change.line), ("choose", ConstructKind::Method, 4));
        // The same text is no change at all.
        assert!(changes(Some(BASE), Some(BASE)).is_empty());
    }

    #[test]
    fn added_and_removed_scopes_are_listed_once_whatever_is_inside_them() {
        let after = format!("{BASE}\npub enum Mode {{\n    Fast,\n    Slow,\n}}\n\nfn added() {{}}\n").replace("fn helper() {}\n", "");
        assert_eq!(
            changes(Some(BASE), Some(&after)),
            [
                ("src/lib.rs::helper()".to_owned(), ChangeState::Removed, 0, 1),
                ("src/lib.rs::Mode".to_owned(), ChangeState::Added, 4, 0),
                ("src/lib.rs::added()".to_owned(), ChangeState::Added, 1, 0),
            ],
            "the variants of the new enum are not listed apart from it"
        );
        // A new file: every scope at its top is added; a file that is gone: removed.
        let new_file = changes(None, Some(BASE));
        assert_eq!(new_file.iter().map(|c| (c.0.as_str(), c.1)).collect::<Vec<_>>(), [("src/lib.rs::Seq", ChangeState::Added), ("src/lib.rs::impl Seq", ChangeState::Added), ("src/lib.rs::helper()", ChangeState::Added)]);
        assert!(changes(Some(BASE), None).iter().all(|c| c.1 == ChangeState::Removed));
    }

    #[test]
    fn white_space_alone_changes_no_scope_when_it_is_ignored() {
        let reflowed = BASE.replace("        let (a, b) = (self, other);", "        let  (a,  b)  =  (self,  other);\n").replace("    fn keep", "\n\n    fn   keep");
        assert!(!changes(Some(BASE), Some(&reflowed)).is_empty(), "as written, the texts differ");
        assert!(compare_texts(Path::new("src/lib.rs"), Some(BASE), Some(&reflowed), true).is_empty(), "with white space ignored nothing changed");
        assert_eq!(line_counts("a\n  b\n", "a\nb\n\n", true), (0, 0));
        assert_eq!(line_counts("a\nb\n", "a\nc\nd\n", false), (2, 1));
    }

    #[test]
    fn a_changed_declaration_is_a_signature_change_and_a_changed_body_is_not() {
        let signature = BASE.replace("fn keep(&self) -> u8 {", "pub fn keep(&self) -> u8 {");
        let found = compare_texts(Path::new("src/lib.rs"), Some(BASE), Some(&signature), false);
        assert_eq!(found.len(), 1);
        assert!(found[0].signature && !found[0].body, "{:?}", found[0]);
        assert!(found[0].passes(KindFilter::Signatures, AccessFilter::All) && !found[0].passes(KindFilter::Structures, AccessFilter::All));
        assert!(found[0].passes(KindFilter::All, AccessFilter::Public), "it is public now");
        assert!(!found[0].passes(KindFilter::All, AccessFilter::PackagePrivate));

        let body = BASE.replace("        self.n\n", "        self.n + 1\n");
        let found = compare_texts(Path::new("src/lib.rs"), Some(BASE), Some(&body), false);
        assert!(found[0].body && !found[0].signature);
        assert!(found[0].passes(KindFilter::Structures, AccessFilter::PackagePrivate) && !found[0].passes(KindFilter::Signatures, AccessFilter::All));
        // The header of a container is its declaration.
        let header = BASE.replace("pub struct Seq { n: u8 }", "pub(crate) struct Seq { n: u8 }");
        let found = compare_texts(Path::new("src/lib.rs"), Some(BASE), Some(&header), false);
        assert_eq!(found.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["src/lib.rs::Seq"]);
        assert!(found[0].signature);
    }

    #[test]
    fn a_container_is_listed_only_when_the_change_is_its_own() {
        // A line of the impl that is in none of its methods.
        let own = BASE.replace("impl Seq {\n", "impl Seq {\n    const LIMIT: u8 = 3;\n");
        let found = changes(Some(BASE), Some(&own));
        assert!(found.iter().any(|c| c.0 == "src/lib.rs::impl Seq::const.1" && c.1 == ChangeState::Added), "{found:?}");
        assert!(!found.iter().any(|c| c.0 == "src/lib.rs::impl Seq"), "the new const is the leaf: {found:?}");
    }

    #[test]
    fn a_comment_above_a_new_scope_does_not_make_its_container_a_changed_scope() {
        let before = "mod tests {\n    fn one() {}\n}\n";
        let after = "mod tests {\n    fn one() {}\n\n    // Regression test for an issue.\n    #[test]\n    fn two() {}\n}\n";
        assert_eq!(changes(Some(before), Some(after)), [("src/lib.rs::mod tests::two()".to_owned(), ChangeState::Added, 2, 0)]);
        assert!(is_comment_line("  // note") && is_comment_line("# python") && !is_comment_line("#[test]") && !is_comment_line("let x = 1; // tail"));
    }

    #[test]
    fn the_summary_counts_scopes_and_files() {
        let mut diff = StructuralDiff { base: "abc".into(), ..Default::default() };
        assert_eq!(diff.summary(), "0 changed scopes \u{b7} 0 files");
        diff.changes = compare_texts(Path::new("a.rs"), None, Some("fn a() {}\nfn b() {}\n"), false);
        diff.changes.extend(compare_texts(Path::new("b.rs"), None, Some("fn c() {}\n"), false));
        assert_eq!((diff.files(), diff.summary().as_str()), (2, "3 changed scopes \u{b7} 2 files"));
        assert_eq!(summary_of(1, 1), "1 changed scope \u{b7} 1 file");
        assert!(diff.get(&ConstructKey::new("a.rs::b()")).is_some() && diff.get(&ConstructKey::new("a.rs::z()")).is_none());
        assert_eq!(ChangeState::Modified.label(), "modified");
    }

    fn key(name: &str) -> ConstructKey {
        ConstructKey::new(format!("src/lib.rs::{name}()"))
    }

    #[test]
    fn story_traces_follow_the_uses_among_the_changed_scopes() {
        let changed: Vec<ConstructKey> = ["a", "b", "c", "d", "e", "lone"].map(key).to_vec();
        let uses = [
            (key("a"), key("b")),
            (key("b"), key("c")),
            // b also uses d, which uses e: an offshoot.
            (key("b"), key("d")),
            (key("d"), key("e")),
            // A use of something that did not change is not part of a story.
            (key("c"), key("unchanged")),
            (key("unchanged"), key("a")),
        ];
        let trails = story_traces(&changed, &uses);
        let texts: Vec<(String, usize)> = trails.iter().map(|trail| (trail.text(), trail.lane)).collect();
        assert_eq!(texts, [("a() \u{2192} b() \u{2192} c()".to_owned(), 0), ("b() \u{2192} d() \u{2192} e()".to_owned(), 1)]);
        assert_eq!(trails[0].steps.len(), 3, "three steps on the main line");
        assert!(!trails.iter().any(|trail| trail.steps.contains(&key("lone"))), "a scope alone is in no trail");
        // A cycle ends where it closes, and nothing changed gives no trail.
        let ring = story_traces(&[key("x"), key("y")], &[(key("x"), key("y")), (key("y"), key("x"))]);
        assert_eq!(ring.iter().map(Trail::text).collect::<Vec<_>>(), ["x() \u{2192} y()"]);
        assert!(story_traces(&[], &uses).is_empty());
        assert!(story_traces(&changed, &[]).is_empty());
    }

    /// The comparison of the recording: ripgrep at `9d738ad0` against
    /// `71d71d2d`. Needs the checkout (`SPATIALCODING_FIXTURES`, see doc-2).
    #[test]
    #[ignore = "needs a checkout of ripgrep at 9d738ad0c009 in SPATIALCODING_FIXTURES"]
    fn ripgrep_tseq_choose_is_modified_plus_8_minus_3() {
        let fixtures = std::env::var_os("SPATIALCODING_FIXTURES").expect("SPATIALCODING_FIXTURES is not set");
        let repo = GitRepo::open(&PathBuf::from(fixtures).join("ripgrep@9d738ad0c009")).expect("the ripgrep checkout");
        let diff = compare(&repo, "71d71d2d", &Side::Revision("9d738ad0c009".into()), false).unwrap();
        let choose = diff.changes.iter().find(|change| change.key.as_str().ends_with("TSeq::choose()")).expect("TSeq::choose changed");
        assert_eq!(choose.key.as_str(), "crates/regex/src/literal.rs::impl TSeq::choose()");
        assert_eq!((choose.state, choose.added, choose.removed), (ChangeState::Modified, 8, 3));
        eprintln!("{}", diff.summary());
        for change in &diff.changes {
            eprintln!("  {:<9} +{:<3} -{:<3} {}", change.state.label(), change.added, change.removed, change.key);
        }
        eprintln!("  unread: {:?}", diff.unread);
        // The recording says "16 changed scopes · 5 files": the same order.
        assert!((6..=40).contains(&diff.changes.len()), "{}", diff.summary());
        assert!(!diff.changes.iter().any(|change| change.key.as_str().ends_with("mod tests")), "a comment above a new test is not a change of the module");
        assert!((2..=6).contains(&diff.files()), "{}", diff.summary());
    }
}
