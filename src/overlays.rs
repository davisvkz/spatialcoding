//! AI overlays: documents an agent wrote about the code, read over the map.
//!
//! A document is a Markdown file of the repository under
//! `.spatial/docs/`: `explain/` (prose), `architecture/` (a walkthrough
//! in groups) or `diffs/` (a review guide of a round of changes). It only
//! *points* at constructs, by a link that names one the way a person writes
//! it:
//!
//! ```text
//! spatialcoding://construct?path=src%2Fwalk.rs%3A%3AWorkerState%3A%3Ascan&excerpt=let%20x
//! ```
//!
//! The link names an identity, not a position: a line added above the
//! construct does not break it. Nothing here touches the edges or the
//! relations; the map is the same with and without documents.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::model::{Construct, ConstructKey, ConstructKind};

/// The folder of the repository the documents are in.
pub const DOCS_DIR: &str = ".spatial/docs";
/// The scheme and host of a construct link.
pub const LINK_PREFIX: &str = "spatialcoding://construct";

/// What kind of document it is, by the folder it is in or its front matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocKind {
    Explain,
    Walkthrough,
    Diff,
}

impl DocKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Explain => "EXPLAIN",
            Self::Walkthrough => "WALKTHROUGH",
            Self::Diff => "REVIEW GUIDE",
        }
    }

    fn of_folder(name: &str) -> Option<Self> {
        match name {
            "explain" => Some(Self::Explain),
            "architecture" => Some(Self::Walkthrough),
            "diffs" => Some(Self::Diff),
            _ => None,
        }
    }

    fn of_word(word: &str) -> Option<Self> {
        match word.trim() {
            "explain" => Some(Self::Explain),
            "walkthrough" | "architecture" => Some(Self::Walkthrough),
            "diff" | "review" => Some(Self::Diff),
            _ => None,
        }
    }
}

/// A construct link: the construct as it is written and, optionally, a piece
/// of its code to land on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstructLink {
    pub path: String,
    pub excerpt: Option<String>,
}

impl ConstructLink {
    /// Reads a `spatialcoding://construct?path=…[&excerpt=…]` link.
    pub fn parse(href: &str) -> Option<Self> {
        let query = href.trim().strip_prefix(LINK_PREFIX)?.strip_prefix('?')?;
        let (mut path, mut excerpt) = (None, None);
        for pair in query.split('&') {
            match pair.split_once('=') {
                Some(("path", value)) => path = Some(percent_decode(value)),
                Some(("excerpt", value)) => excerpt = Some(percent_decode(value)),
                _ => {}
            }
        }
        let path = path.filter(|path| !path.is_empty())?;
        Some(Self {
            path,
            excerpt: excerpt.filter(|text| !text.is_empty()),
        })
    }

    /// The link for `key`, as an agent would write it.
    pub fn href(key: &str) -> String {
        format!("{LINK_PREFIX}?path={}", percent_encode(key))
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |byte: Option<&u8>| {
        byte.and_then(|b| (*b as char).to_digit(16))
            .map(|digit| digit as u8)
    };
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], hex(bytes.get(at + 1)), hex(bytes.get(at + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            (b'+', ..) => {
                out.push(b' ');
                at += 1;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A key the way a person writes it in a link: no `()` after a function, no
/// `impl` or `mod` before a name, an impl named by the type it is for.
/// `chain` is the construct and the constructs that hold it, innermost last,
/// starting at the file.
fn written_form(chain: &[&Construct]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for construct in chain {
        match construct.kind {
            ConstructKind::File => parts.push(construct.key.as_str().to_owned()),
            ConstructKind::Directory => {}
            ConstructKind::Impl | ConstructKind::TraitImpl => {
                let name = construct.name.split('<').next().unwrap_or(&construct.name);
                parts.push(name.rsplit("::").next().unwrap_or(name).trim().to_owned());
            }
            _ if construct.name.is_empty() => {
                // An unnamed row keeps the segment its key ends with.
                parts.push(
                    construct
                        .key
                        .as_str()
                        .rsplit("::")
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                );
            }
            _ => parts.push(construct.name.clone()),
        }
    }
    parts.join("::")
}

/// The written form with the generic arguments and blanks a writer may add
/// or leave out removed, to compare two of them.
fn loosened(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            c if depth == 0 && !c.is_whitespace() => out.push(c),
            _ => {}
        }
    }
    out.replace("()", "")
}

/// What a link's path turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// The construct the link names.
    Construct(ConstructKey),
    /// Several constructs are written that way; this is the first in source
    /// order, and how many there are.
    Ambiguous(ConstructKey, usize),
    /// The construct is not in this revision; the file it would be in is.
    FileOnly(ConstructKey),
    /// Neither the construct nor its file is known.
    Missing,
}

impl Resolved {
    /// Where to take the canvas, if anywhere.
    pub fn key(&self) -> Option<&ConstructKey> {
        match self {
            Self::Construct(key) | Self::Ambiguous(key, _) | Self::FileOnly(key) => Some(key),
            Self::Missing => None,
        }
    }

    /// What to tell the reader when the link did not name one construct.
    pub fn notice(&self, path: &str) -> Option<String> {
        match self {
            Self::Construct(_) => None,
            Self::Ambiguous(key, count) => {
                Some(format!("{path} names {count} constructs; showing {key}"))
            }
            Self::FileOnly(file) => Some(format!(
                "{path} is not in this revision; showing its file {file}"
            )),
            Self::Missing => Some(format!(
                "{path} is not in this revision, and neither is its file"
            )),
        }
    }
}

/// The constructs of the open files, by the way each is written in a link.
#[derive(Debug, Default, Clone)]
pub struct LinkIndex {
    by_form: BTreeMap<String, Vec<ConstructKey>>,
    keys: BTreeMap<String, ConstructKey>,
    files: BTreeMap<String, ConstructKey>,
}

impl LinkIndex {
    /// Builds the index from the constructs of each file (`constructs[0]` is
    /// the file, the rest are in source order).
    pub fn build<'a>(files: impl IntoIterator<Item = &'a [Construct]>) -> Self {
        let mut index = Self::default();
        for constructs in files {
            let by_key: BTreeMap<&str, &Construct> =
                constructs.iter().map(|c| (c.key.as_str(), c)).collect();
            for construct in constructs {
                if matches!(
                    construct.kind,
                    ConstructKind::Header | ConstructKind::Footer
                ) {
                    continue;
                }
                let mut chain = vec![construct];
                let mut at = construct;
                while let Some(parent) = at.parent.as_ref().and_then(|key| by_key.get(key.as_str()))
                {
                    chain.push(parent);
                    at = parent;
                }
                chain.reverse();
                index
                    .by_form
                    .entry(loosened(&written_form(&chain)))
                    .or_default()
                    .push(construct.key.clone());
                index
                    .keys
                    .insert(construct.key.as_str().to_owned(), construct.key.clone());
                if construct.kind == ConstructKind::File {
                    index
                        .files
                        .insert(construct.key.as_str().to_owned(), construct.key.clone());
                }
            }
        }
        index
    }

    /// The construct `path` names: its exact key, else the constructs written
    /// that way, else the file the path starts with.
    pub fn resolve(&self, path: &str) -> Resolved {
        if let Some(key) = self.keys.get(path) {
            return Resolved::Construct(key.clone());
        }
        match self.by_form.get(&loosened(path)).map(Vec::as_slice) {
            Some([only]) => return Resolved::Construct(only.clone()),
            Some([first, rest @ ..]) => return Resolved::Ambiguous(first.clone(), rest.len() + 1),
            _ => {}
        }
        let file = path.split("::").next().unwrap_or(path);
        match self.files.get(file) {
            Some(key) => Resolved::FileOnly(key.clone()),
            None => Resolved::Missing,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// A group of a walkthrough: a title, what it says and the constructs it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub text: String,
    /// Construct keys or written paths, in the order the document lists them.
    pub keys: Vec<String>,
}

/// A document, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// From the project root, with `/`.
    pub path: String,
    pub kind: DocKind,
    pub title: String,
    /// The Markdown without its front matter.
    pub body: String,
    /// The groups of a walkthrough; one group holding every key for a
    /// document without sections; empty for prose with no listed key.
    pub groups: Vec<Group>,
}

impl Document {
    /// Reads a document from its text. `relative` is its path from the
    /// project root, which says its kind unless the front matter does.
    pub fn parse(relative: &str, text: &str) -> Self {
        let (front, body) = split_front_matter(text);
        let folder = relative
            .strip_prefix(DOCS_DIR)
            .unwrap_or(relative)
            .trim_start_matches('/')
            .split('/')
            .next()
            .unwrap_or("");
        let front_value = |name: &str| {
            front.lines().find_map(|line| {
                line.strip_prefix(name)?
                    .trim_start()
                    .strip_prefix(':')
                    .map(|value| value.trim().trim_matches('"').to_owned())
            })
        };
        let kind = front_value("kind")
            .and_then(|word| DocKind::of_word(&word))
            .or_else(|| DocKind::of_folder(folder))
            .unwrap_or(DocKind::Explain);
        let heading = body
            .lines()
            .find_map(|line| line.strip_prefix("# ").map(|title| title.trim().to_owned()));
        let file_name = relative
            .rsplit('/')
            .next()
            .unwrap_or(relative)
            .trim_end_matches(".md")
            .replace('-', " ");
        let title = front_value("title")
            .filter(|title| !title.is_empty())
            .or(heading)
            .unwrap_or(file_name);
        Self {
            path: relative.to_owned(),
            kind,
            title,
            groups: groups_of(body),
            body: body.to_owned(),
        }
    }

    /// How many constructs the groups list.
    pub fn steps(&self) -> usize {
        self.groups.iter().map(|group| group.keys.len()).sum()
    }

    /// `4 groups · 16 steps`.
    pub fn summary(&self) -> String {
        let plural = |count: usize, one: &str, many: &str| {
            format!("{count} {}", if count == 1 { one } else { many })
        };
        format!(
            "{} \u{b7} {}",
            plural(self.groups.len(), "group", "groups"),
            plural(self.steps(), "step", "steps")
        )
    }

    /// Every construct link of the body, in order.
    pub fn links(&self) -> Vec<ConstructLink> {
        let mut links = Vec::new();
        let mut rest = self.body.as_str();
        while let Some(at) = rest.find(LINK_PREFIX) {
            let tail = &rest[at..];
            let end = tail
                .find(|c: char| c == ')' || c == '>' || c == '"' || c.is_whitespace())
                .unwrap_or(tail.len());
            links.extend(ConstructLink::parse(&tail[..end]));
            rest = &tail[end..];
        }
        links
    }
}

/// The front matter between two `---` lines at the top, and the rest.
fn split_front_matter(text: &str) -> (&str, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return ("", text);
    };
    match rest.find("\n---") {
        Some(end) => {
            let after = &rest[end + 4..];
            (
                &rest[..end],
                after
                    .strip_prefix('\n')
                    .or_else(|| after.strip_prefix("\r\n"))
                    .unwrap_or(after),
            )
        }
        None => ("", text),
    }
}

/// The groups of a body: each `##` section with the keys its list items name
/// in backticks. A body without sections is one group when it lists a key.
fn groups_of(body: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut loose = Group {
        title: String::new(),
        text: String::new(),
        keys: Vec::new(),
    };
    for line in body.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            // `Title {#anchor}`: the anchor is not part of the title.
            let title = title.split(" {#").next().unwrap_or(title).trim().to_owned();
            groups.push(Group {
                title,
                text: String::new(),
                keys: Vec::new(),
            });
            continue;
        }
        let group = groups.last_mut().unwrap_or(&mut loose);
        let item = line
            .trim_start()
            .strip_prefix("- ")
            .or_else(|| line.trim_start().strip_prefix("* "));
        match item.and_then(|item| item.trim().strip_prefix('`')?.split('`').next()) {
            Some(key) if !key.is_empty() => group.keys.push(key.to_owned()),
            _ if !line.trim().is_empty() && !line.starts_with('#') => {
                if !group.text.is_empty() {
                    group.text.push(' ');
                }
                group.text.push_str(line.trim());
            }
            _ => {}
        }
    }
    if groups.is_empty() && !loose.keys.is_empty() {
        groups.push(loose);
    }
    groups
}

/// The documents of the project at `root`, sorted by path. A file that
/// cannot be read is left out.
pub fn scan(root: &Path) -> Vec<Document> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root.join(DOCS_DIR), &mut files);
    files.sort();
    files
        .iter()
        .filter_map(|path| {
            let relative = path
                .strip_prefix(root)
                .ok()?
                .iter()
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            Some(Document::parse(
                &relative,
                &std::fs::read_to_string(path).ok()?,
            ))
        })
        .collect()
}

/// The line of `construct` the excerpt is on (0-based), when its text has it;
/// else the line it is declared on.
pub fn excerpt_line(source: &str, construct: &Construct, excerpt: Option<&str>) -> usize {
    let found = excerpt.and_then(|excerpt| {
        let body = source.get(construct.byte_range.clone())?;
        let at = construct.byte_range.start + body.find(excerpt.trim())?;
        Some(source[..at].bytes().filter(|b| *b == b'\n').count())
    });
    found.unwrap_or(construct.decl_line)
}

/// The outline around a group of rectangles: their convex hull, as a closed
/// polygon in counter-clockwise order. Empty for no rectangle.
pub fn hull(rects: &[egui::Rect]) -> Vec<egui::Pos2> {
    let mut points: Vec<egui::Pos2> = rects
        .iter()
        .flat_map(|rect| {
            [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]
        })
        .collect();
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let cross = |o: egui::Pos2, a: egui::Pos2, b: egui::Pos2| {
        (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
    };
    let mut out: Vec<egui::Pos2> = Vec::with_capacity(points.len() * 2);
    for pass in 0..2 {
        let start = out.len();
        let ordered: Box<dyn Iterator<Item = &egui::Pos2>> = if pass == 0 {
            Box::new(points.iter())
        } else {
            Box::new(points.iter().rev())
        };
        for &point in ordered {
            while out.len() >= start + 2
                && cross(out[out.len() - 2], out[out.len() - 1], point) <= 0.0
            {
                out.pop();
            }
            out.push(point);
        }
        out.pop();
    }
    out
}

/// The paragraph `AGENTS.md` (or `CLAUDE.md`) carries to have agents write a
/// review guide after a round of changes.
pub const REVIEW_GUIDE_HEADING: &str = "## Review guide";

/// Whether the project's agent instructions ask for review guides.
pub fn has_review_guide(root: &Path) -> bool {
    ["AGENTS.md", "CLAUDE.md"].iter().any(|name| {
        std::fs::read_to_string(root.join(name)).is_ok_and(|text| {
            text.contains(REVIEW_GUIDE_HEADING) && text.contains(".spatial/docs/diffs")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::scopes::extract;

    const WALK: &str = "pub struct WorkerState { n: u8 }\n\nimpl WorkerState {\n    pub fn scan(&self) {\n        let (tx, rx) = bounded(2);\n    }\n}\n\nimpl std::fmt::Debug for WorkerState {\n    fn fmt(&self) {}\n}\n\npub fn scan() {}\n\nmod inner {\n    pub fn helper() {}\n}\n";

    fn index() -> (LinkIndex, Vec<Construct>, Vec<Construct>) {
        let walk = extract(Path::new("src/walk.rs"), WALK);
        let main = extract(Path::new("src/main.rs"), "fn main() {}\nfn run() {}\n");
        (
            LinkIndex::build([walk.as_slice(), main.as_slice()]),
            walk,
            main,
        )
    }

    #[test]
    fn a_link_is_read_with_its_path_and_excerpt_decoded() {
        let link = ConstructLink::parse("spatialcoding://construct?path=src%2Fwalk.rs%3A%3AWorkerState%3A%3Ascan&excerpt=let%20%28tx%2C%20rx%29%20%3D%20bounded%282%29%3B").unwrap();
        assert_eq!(link.path, "src/walk.rs::WorkerState::scan");
        assert_eq!(link.excerpt.as_deref(), Some("let (tx, rx) = bounded(2);"));
        assert_eq!(
            ConstructLink::parse("spatialcoding://construct?path=src/main.rs::run")
                .unwrap()
                .excerpt,
            None
        );
        for not_one in [
            "cc://file/src/main.rs",
            "spatialcoding://construct",
            "spatialcoding://construct?path=",
            "https://example.com",
        ] {
            assert_eq!(ConstructLink::parse(not_one), None, "{not_one}");
        }
        // What is written for a key reads back as that key.
        let href = ConstructLink::href("src/walk.rs::impl WorkerState::scan()");
        assert_eq!(
            ConstructLink::parse(&href).unwrap().path,
            "src/walk.rs::impl WorkerState::scan()"
        );
    }

    #[test]
    fn a_link_names_a_construct_the_way_a_person_writes_it() {
        let (index, ..) = index();
        let key = |path: &str| index.resolve(path).key().map(|key| key.to_string());
        // Without `()` and without `impl`.
        assert_eq!(
            key("src/walk.rs::WorkerState::scan").as_deref(),
            Some("src/walk.rs::impl WorkerState::scan()")
        );
        // The free function of the same name is another construct.
        assert_eq!(
            key("src/walk.rs::scan").as_deref(),
            Some("src/walk.rs::scan()")
        );
        assert_eq!(
            key("src/main.rs::run").as_deref(),
            Some("src/main.rs::run()")
        );
        // The canonical key itself, a type, a file and a module's function.
        assert_eq!(
            key("src/walk.rs::impl WorkerState::scan()").as_deref(),
            Some("src/walk.rs::impl WorkerState::scan()")
        );
        // A type is its own key, though its impls are written the same way.
        assert_eq!(
            index.resolve("src/walk.rs::WorkerState"),
            Resolved::Construct(ConstructKey::new("src/walk.rs::WorkerState"))
        );
        // Two methods written the same: the first in source order, and a count.
        let twice = extract(Path::new("a.rs"), "struct S { n: u8 }\nimpl S {\n    fn f(&self) {}\n}\nimpl Clone for S {\n    fn f(&self) {}\n}\n");
        let ambiguous = LinkIndex::build([twice.as_slice()]).resolve("a.rs::S::f");
        assert_eq!(
            ambiguous,
            Resolved::Ambiguous(ConstructKey::new("a.rs::impl S::f()"), 2)
        );
        assert!(ambiguous
            .notice("a.rs::S::f")
            .unwrap()
            .contains("names 2 constructs"));
        assert_eq!(key("src/walk.rs").as_deref(), Some("src/walk.rs"));
        assert_eq!(
            key("src/walk.rs::inner::helper").as_deref(),
            Some("src/walk.rs::mod inner::helper()")
        );
        // `()` written or not is the same name.
        assert_eq!(key("src/main.rs::run()"), key("src/main.rs::run"));
    }

    #[test]
    fn a_link_to_what_is_gone_falls_back_to_the_file_and_says_so() {
        let (index, ..) = index();
        let gone = index.resolve("src/walk.rs::WorkerState::vanished");
        assert_eq!(gone, Resolved::FileOnly(ConstructKey::new("src/walk.rs")));
        assert!(gone
            .notice("src/walk.rs::WorkerState::vanished")
            .unwrap()
            .contains("not in this revision"));
        let nowhere = index.resolve("src/nowhere.rs::f");
        assert_eq!((nowhere.key(), nowhere.notice("x").is_some()), (None, true));
        assert_eq!(
            index.resolve("src/main.rs::run").notice("x"),
            None,
            "a link that resolves says nothing"
        );
        assert!(LinkIndex::default().is_empty());
    }

    #[test]
    fn a_line_added_above_a_construct_does_not_move_its_link() {
        let (before, ..) = index();
        let shifted = format!("// a new comment\n\n{WALK}");
        let walk = extract(Path::new("src/walk.rs"), &shifted);
        let after = LinkIndex::build([walk.as_slice()]);
        let path = "src/walk.rs::WorkerState::scan";
        assert_eq!(
            before.resolve(path).key(),
            after.resolve(path).key(),
            "the same construct"
        );
        // And the excerpt lands on its line, wherever that is now.
        let scan = walk
            .iter()
            .find(|c| c.key.as_str() == "src/walk.rs::impl WorkerState::scan()")
            .unwrap();
        assert_eq!(
            excerpt_line(&shifted, scan, Some("let (tx, rx) = bounded(2);")),
            6
        );
        assert_eq!(
            excerpt_line(&shifted, scan, Some("not there")),
            scan.decl_line
        );
        assert_eq!(excerpt_line(&shifted, scan, None), 5);
    }

    const WALKTHROUGH: &str = "---\nkind: walkthrough\ntitle: How a Record Reaches a Logger\n---\n\nIntro line.\n\n## Call site macros {#call-site-macros}\nThe level macros expand\nin the caller's crate.\n\n- `src/macros.rs`\n\n## Private API bridge\nHidden entry point.\n\n- `src/__private_api.rs::log()`\n- `src/__private_api.rs::log_impl()`\n* `src/__private_api.rs::enabled()`\n- not a key\n";

    #[test]
    fn a_walkthrough_is_read_as_groups_of_keys() {
        let doc = Document::parse(
            ".spatial/docs/architecture/how-a-record-reaches-a-logger.md",
            WALKTHROUGH,
        );
        assert_eq!(
            (doc.kind, doc.title.as_str()),
            (DocKind::Walkthrough, "How a Record Reaches a Logger")
        );
        assert_eq!(doc.groups.len(), 2);
        assert_eq!(
            doc.groups[0].title, "Call site macros",
            "the anchor is not part of the title"
        );
        assert_eq!(
            doc.groups[0].text,
            "The level macros expand in the caller's crate."
        );
        assert_eq!(doc.groups[0].keys, ["src/macros.rs"]);
        assert_eq!(doc.groups[1].keys.len(), 3);
        assert_eq!(
            (doc.steps(), doc.summary().as_str()),
            (4, "2 groups \u{b7} 4 steps")
        );
        assert!(
            !doc.body.starts_with("---"),
            "the front matter is not shown"
        );
    }

    #[test]
    fn the_kind_and_title_come_from_the_folder_and_the_heading_without_front_matter() {
        let explain = Document::parse(".spatial/docs/explain/how-a-pattern-becomes-paths.md", "# How a pattern becomes paths\n\nSee [run](spatialcoding://construct?path=src%2Fmain.rs%3A%3Arun) and [scan](spatialcoding://construct?path=src%2Fwalk.rs%3A%3Ascan&excerpt=x).\n");
        assert_eq!(
            (explain.kind, explain.title.as_str()),
            (DocKind::Explain, "How a pattern becomes paths")
        );
        assert!(explain.groups.is_empty());
        let links = explain.links();
        assert_eq!(
            links
                .iter()
                .map(|link| link.path.as_str())
                .collect::<Vec<_>>(),
            ["src/main.rs::run", "src/walk.rs::scan"]
        );
        assert_eq!(links[1].excerpt.as_deref(), Some("x"));
        let diff = Document::parse(
            ".spatial/docs/diffs/round-1.md",
            "No heading here.\n\n- `src/main.rs::run()`\n",
        );
        assert_eq!(
            (diff.kind, diff.title.as_str(), diff.summary().as_str()),
            (DocKind::Diff, "round 1", "1 group \u{b7} 1 step")
        );
        assert_eq!(DocKind::Diff.label(), "REVIEW GUIDE");
    }

    #[test]
    fn a_hull_goes_round_the_outer_corners_of_its_rectangles() {
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
        };
        assert!(hull(&[]).is_empty());
        // One rectangle is its own hull.
        assert_eq!(hull(&[rect(0.0, 0.0, 10.0, 5.0)]).len(), 4);
        // Two apart: the inner corners that face each other are not on it,
        // and a rectangle inside changes nothing.
        let two = hull(&[rect(0.0, 0.0, 10.0, 10.0), rect(100.0, 40.0, 10.0, 10.0)]);
        assert_eq!(two.len(), 6);
        assert!(two.contains(&egui::pos2(0.0, 0.0)) && two.contains(&egui::pos2(110.0, 50.0)));
        assert!(
            !two.contains(&egui::pos2(10.0, 10.0)) && !two.contains(&egui::pos2(100.0, 40.0)),
            "the corners that face each other"
        );
        let with_inner = hull(&[
            rect(0.0, 0.0, 10.0, 10.0),
            rect(100.0, 40.0, 10.0, 10.0),
            rect(50.0, 22.0, 4.0, 4.0),
        ]);
        assert_eq!(with_inner, two);
        // Every corner of every rectangle is inside or on the hull.
        let inside = |p: egui::Pos2| {
            let sides: Vec<f32> = two
                .iter()
                .zip(two.iter().cycle().skip(1))
                .map(|(a, b)| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x))
                .collect();
            sides.iter().all(|side| *side >= -1e-3) || sides.iter().all(|side| *side <= 1e-3)
        };
        assert!(
            inside(egui::pos2(5.0, 5.0))
                && inside(egui::pos2(100.0, 40.0))
                && !inside(egui::pos2(100.0, 0.0))
        );
    }

    #[test]
    fn documents_are_found_under_the_docs_folder_and_nowhere_else() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(scan(root).is_empty(), "no folder, no documents");
        let write = |relative: &str, text: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".spatial/docs/explain/b.md", "# B\n");
        write(".spatial/docs/architecture/a.md", WALKTHROUGH);
        write(".spatial/docs/explain/notes.txt", "not a document");
        write("docs/explain/c.md", "# elsewhere\n");
        let found = scan(root);
        assert_eq!(
            found
                .iter()
                .map(|doc| doc.path.as_str())
                .collect::<Vec<_>>(),
            [
                ".spatial/docs/architecture/a.md",
                ".spatial/docs/explain/b.md"
            ]
        );
        assert_eq!(found[0].kind, DocKind::Walkthrough);

        assert!(!has_review_guide(root));
        write(
            "AGENTS.md",
            "# Agents\n\n## Review guide\n\nWrite it to `.spatial/docs/diffs/`.\n",
        );
        assert!(has_review_guide(root));
    }
}
