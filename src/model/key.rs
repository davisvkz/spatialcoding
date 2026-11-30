//! The stable identity of a construct.
//!
//! A key is a plain string built from the code: a project-relative path, then
//! one segment per nesting level, joined by `::`.
//!
//! ```text
//! crates/core            a directory (the project root is ".")
//! src/walk.rs            a file
//! src/walk.rs::WorkerState                       a type
//! src/walk.rs::impl WorkerState::scan()          a method
//! src/walk.rs::impl Flag for Heading::doc_long() a method of a trait impl
//! src/walk.rs::import.3                          the third `use` of the file
//! src/walk.rs::impl Standard<W>+1::sink()        the second impl with that header
//! ```
//!
//! A key is **not parsed back into segments**: an impl header may itself
//! contain `::` (`impl std::fmt::Display for Flag`), so the text alone cannot
//! tell where one segment ends. The model records each construct's parent and
//! children; a key is only ever compared, hashed and looked up as a whole.

use std::fmt;
use std::path::{Component, Path};
use std::str::FromStr;
use std::sync::Arc;

/// The text between keys of nested constructs.
const SEPARATOR: &str = "::";

/// Stable identity of a directory, a file or a construct inside a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConstructKey(Arc<str>);

impl ConstructKey {
    /// The key of the project root directory.
    pub const ROOT: &'static str = ".";

    /// Wraps an existing key text (a link, a document, a test fixture).
    pub fn new(text: impl Into<Arc<str>>) -> Self {
        Self(text.into())
    }

    /// The key of a directory, from its path relative to the project root.
    /// An empty path is the root, `"."`.
    pub fn directory(relative: &Path) -> Self {
        let text = slash_path(relative);
        Self::new(if text.is_empty() { Self::ROOT.to_owned() } else { text })
    }

    /// The key of a file, from its path relative to the project root.
    pub fn file(relative: &Path) -> Self {
        Self::new(slash_path(relative))
    }

    /// The key of a construct nested directly inside this one.
    pub fn child(&self, segment: &Segment) -> Self {
        Self::new(format!("{}{SEPARATOR}{segment}", self.0))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The path before the first `::`: the file (or directory) the construct
    /// belongs to. Paths do not contain `::`, so this is always exact.
    pub fn file_part(&self) -> &str {
        self.0.split_once(SEPARATOR).map_or(&self.0, |(path, _)| path)
    }

    /// Whether this is a directory or a file, not a construct inside one.
    pub fn is_path(&self) -> bool {
        !self.0.contains(SEPARATOR)
    }
}

/// A key is hashed and compared as its text, so a map of keys can be looked
/// up with the text alone.
impl std::borrow::Borrow<str> for ConstructKey {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConstructKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ConstructKey {
    type Err = std::convert::Infallible;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(text))
    }
}

/// One nesting level of a key. `dup` is 0 for the first construct with that
/// text under the same parent; the next ones get `+1`, `+2`…
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// A type, field, variant or any other construct known by its name.
    Named { name: String, dup: u32 },
    /// A function or method: the name followed by `()`.
    Fn { name: String, dup: u32 },
    /// An impl block: `impl Type` or `impl Trait for Type`, with the header
    /// as written in the source (the impl's own generics left out).
    Impl { header: String, dup: u32 },
    /// A module: `mod name`.
    Mod { name: String, dup: u32 },
    /// A construct without a name of its own, numbered by kind under its
    /// parent from 1: `import.1`, `const.2`.
    Anon { kind: String, n: u32 },
    /// The opening line(s) of a container, up to and including its `{`.
    Header,
    /// The closing line of a container, its `}`.
    Footer,
    /// The body of a file, the parent of synthetic groups.
    Body,
    /// A group of items reachable only through one item: `{gate.main()}`.
    Gate(String),
    /// A type grouped with its impls: `{type.GlobSet}`.
    TypeGroup(String),
}

impl Segment {
    /// The same segment with another duplicate number.
    pub fn with_dup(mut self, number: u32) -> Self {
        if let Self::Named { dup, .. }
        | Self::Fn { dup, .. }
        | Self::Impl { dup, .. }
        | Self::Mod { dup, .. } = &mut self
        {
            *dup = number;
        }
        self
    }
}

impl fmt::Display for Segment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dup = |f: &mut fmt::Formatter<'_>, dup: u32| {
            if dup > 0 { write!(f, "+{dup}") } else { Ok(()) }
        };
        match self {
            Self::Named { name, dup: d } => {
                f.write_str(name)?;
                dup(f, *d)
            }
            Self::Fn { name, dup: d } => {
                write!(f, "{name}()")?;
                dup(f, *d)
            }
            Self::Impl { header, dup: d } => {
                write!(f, "impl {header}")?;
                dup(f, *d)
            }
            Self::Mod { name, dup: d } => {
                write!(f, "mod {name}")?;
                dup(f, *d)
            }
            Self::Anon { kind, n } => write!(f, "{kind}.{n}"),
            Self::Header => f.write_str("{header}"),
            Self::Footer => f.write_str("{footer}"),
            Self::Body => f.write_str("{body}"),
            Self::Gate(name) => write!(f, "{{gate.{name}}}"),
            Self::TypeGroup(name) => write!(f, "{{type.{name}}}"),
        }
    }
}

/// `a/b/c.rs` with `/` on every platform; `.` components are dropped.
fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Segment {
        Segment::Named { name: name.into(), dup: 0 }
    }

    #[test]
    fn paths_become_directory_and_file_keys() {
        assert_eq!(ConstructKey::directory(Path::new("")).as_str(), ".");
        assert_eq!(ConstructKey::directory(Path::new("./")).as_str(), ".");
        assert_eq!(ConstructKey::directory(Path::new("crates/core")).as_str(), "crates/core");
        assert_eq!(ConstructKey::file(Path::new("./src/walk.rs")).as_str(), "src/walk.rs");
        assert!(ConstructKey::file(Path::new("src/walk.rs")).is_path());
    }

    #[test]
    fn segments_render_as_the_etchpad_keys_do() {
        let file = ConstructKey::file(Path::new("src/walk.rs"));
        let imp = file.child(&Segment::Impl { header: "WorkerState".into(), dup: 0 });
        let method = imp.child(&Segment::Fn { name: "scan".into(), dup: 0 });
        assert_eq!(method.as_str(), "src/walk.rs::impl WorkerState::scan()");

        let second = file.child(&Segment::Impl { header: "Standard<W>".into(), dup: 1 });
        assert_eq!(
            second.child(&Segment::Fn { name: "sink".into(), dup: 0 }).as_str(),
            "src/walk.rs::impl Standard<W>+1::sink()"
        );
        assert_eq!(file.child(&Segment::Anon { kind: "import".into(), n: 3 }).as_str(), "src/walk.rs::import.3");
        assert_eq!(imp.child(&Segment::Header).as_str(), "src/walk.rs::impl WorkerState::{header}");
        assert_eq!(imp.child(&Segment::Footer).as_str(), "src/walk.rs::impl WorkerState::{footer}");
        assert_eq!(
            file.child(&Segment::Mod { name: "tests".into(), dup: 0 }).as_str(),
            "src/walk.rs::mod tests"
        );
        assert_eq!(
            file.child(&Segment::Gate("main()".into())).as_str(),
            "src/walk.rs::{gate.main()}"
        );
        assert_eq!(
            file.child(&Segment::TypeGroup("GlobSet".into())).as_str(),
            "src/walk.rs::{type.GlobSet}"
        );
    }

    #[test]
    fn a_duplicate_number_is_a_suffix_of_the_segment() {
        assert_eq!(named("x").with_dup(2).to_string(), "x+2");
        assert_eq!(Segment::Fn { name: "f".into(), dup: 0 }.with_dup(1).to_string(), "f()+1");
        assert_eq!(Segment::Header.with_dup(5).to_string(), "{header}");
    }

    #[test]
    fn the_file_part_is_the_path_before_the_first_separator() {
        let key = ConstructKey::new("crates/core/flags/defs.rs::impl Flag for Heading::doc_long()");
        assert_eq!(key.file_part(), "crates/core/flags/defs.rs");
        assert!(!key.is_path());
        assert_eq!(ConstructKey::new("crates/core").file_part(), "crates/core");
    }

    #[test]
    fn a_key_survives_display_and_from_str() {
        let key = ConstructKey::new("src/a.rs::impl std::fmt::Display for Flag::fmt()");
        let again: ConstructKey = key.to_string().parse().unwrap();
        assert_eq!(key, again);
    }
}
