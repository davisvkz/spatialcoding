//! The model of a project: directories, files and the constructs inside them.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use super::construct::{Access, Construct, ConstructKind, Hue, ScopeVariant};
use super::key::ConstructKey;
use crate::analysis::dependencies::LineSpan;
use crate::analysis::scopes;

/// Every directory, file and construct of a project at one revision.
///
/// Building it is deterministic: the same files give the same constructs in
/// the same order, whatever order they were passed in. The order is a
/// depth-first walk where each directory lists its entries by name, and each
/// file lists its constructs in source order.
#[derive(Debug, Clone)]
pub struct Model {
    revision: u64,
    constructs: Vec<Construct>,
    index: HashMap<ConstructKey, usize>,
}

impl Model {
    /// Builds the model of `files`: each path relative to the project root and
    /// the file's text. `revision` only labels the result, so a consumer can
    /// tell whether a model is the latest one.
    pub fn build(files: impl IntoIterator<Item = (PathBuf, Arc<str>)>, revision: u64) -> Self {
        let mut files: Vec<(Vec<String>, Arc<str>)> = files
            .into_iter()
            .map(|(path, text)| (parts(&path), text))
            .filter(|(parts, _)| !parts.is_empty())
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let mut model = Self { revision, constructs: Vec::new(), index: HashMap::new() };
        model.push(directory(ConstructKey::new(ConstructKey::ROOT), None, "."));

        // The directories currently open, from the root down: name and key.
        let root = ConstructKey::new(ConstructKey::ROOT);
        let mut open: Vec<(String, ConstructKey)> = Vec::new();
        for (parts, text) in files {
            let (name, dirs) = parts.split_last().expect("filtered to non-empty");
            let shared = open.iter().zip(dirs).take_while(|((open, _), dir)| open == *dir).count();
            open.truncate(shared);
            for dir in &dirs[shared..] {
                let parent = open.last().map_or_else(|| root.clone(), |(_, key)| key.clone());
                let path: PathBuf = open.iter().map(|(name, _)| name).chain([dir]).collect();
                let key = ConstructKey::directory(&path);
                model.attach(&parent, directory(key.clone(), Some(parent.clone()), dir));
                open.push((dir.clone(), key));
            }
            let parent = open.last().map_or_else(|| root.clone(), |(_, key)| key.clone());
            let relative: PathBuf = dirs.iter().chain([name]).collect();
            let mut scopes = scopes::extract(&relative, &text);
            scopes[0].parent = Some(parent.clone());
            let file = scopes[0].key.clone();
            if let Some(at) = model.index_of(&parent) {
                model.constructs[at].children.push(file);
            }
            for construct in scopes {
                model.push(construct);
            }
        }
        model
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The project root directory, `.`.
    pub fn root(&self) -> &Construct {
        &self.constructs[0]
    }

    pub fn get(&self, key: &ConstructKey) -> Option<&Construct> {
        self.index.get(key).map(|&at| &self.constructs[at])
    }

    pub fn contains(&self, key: &ConstructKey) -> bool {
        self.index.contains_key(key)
    }

    /// Every construct, in the model's deterministic order.
    pub fn iter(&self) -> impl Iterator<Item = &Construct> {
        self.constructs.iter()
    }

    pub fn len(&self) -> usize {
        self.constructs.len()
    }

    /// Never true: a model always has its root.
    pub fn is_empty(&self) -> bool {
        self.constructs.is_empty()
    }

    /// The direct children of `key`, in order.
    pub fn children<'a>(&'a self, key: &ConstructKey) -> impl Iterator<Item = &'a Construct> {
        self.get(key)
            .into_iter()
            .flat_map(|construct| construct.children.iter())
            .filter_map(|child| self.get(child))
    }

    /// The construct that contains `key`.
    pub fn parent_of(&self, key: &ConstructKey) -> Option<&Construct> {
        self.get(key)?.parent.as_ref().and_then(|parent| self.get(parent))
    }

    fn index_of(&self, key: &ConstructKey) -> Option<usize> {
        self.index.get(key).copied()
    }

    /// Adds `construct` as the last child of `parent` and indexes it.
    fn attach(&mut self, parent: &ConstructKey, construct: Construct) {
        if let Some(at) = self.index_of(parent) {
            self.constructs[at].children.push(construct.key.clone());
        }
        self.push(construct);
    }

    fn push(&mut self, construct: Construct) {
        let previous = self.index.insert(construct.key.clone(), self.constructs.len());
        debug_assert!(previous.is_none(), "duplicate construct key {}", construct.key);
        self.constructs.push(construct);
    }
}

fn directory(key: ConstructKey, parent: Option<ConstructKey>, name: &str) -> Construct {
    Construct {
        key,
        parent,
        variant: ScopeVariant::Directory,
        kind: ConstructKind::Directory,
        hue: Some(Hue::Directory),
        name: name.to_owned(),
        access: Access::Unknown,
        byte_range: 0..0,
        lines: LineSpan { start: 0, end: 0 },
        decl_line: 0,
        name_range: None,
        children: Vec::new(),
        gate: None,
    }
}

/// The normal components of a relative path.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<(PathBuf, Arc<str>)> {
        list.iter().map(|(path, text)| (PathBuf::from(path), Arc::from(*text))).collect()
    }

    fn sample() -> Vec<(PathBuf, Arc<str>)> {
        files(&[
            ("src/main.rs", "fn main() {}\n"),
            ("crates/core/src/a.rs", "pub enum A {}\nimpl A { fn f(&self) {} }\n"),
            ("README.md", "# hi\n"),
            ("crates/core/Cargo.toml", "[package]\n"),
        ])
    }

    fn keys(model: &Model) -> Vec<String> {
        model.iter().map(|c| c.key.to_string()).collect()
    }

    #[test]
    fn the_model_walks_directories_then_files_by_name() {
        let model = Model::build(sample(), 7);
        assert_eq!(model.revision(), 7);
        assert_eq!(
            keys(&model),
            [
                ".",
                "README.md",
                "crates",
                "crates/core",
                "crates/core/Cargo.toml",
                "crates/core/src",
                "crates/core/src/a.rs",
                "crates/core/src/a.rs::A",
                "crates/core/src/a.rs::A::{header}",
                "crates/core/src/a.rs::A::{footer}",
                "crates/core/src/a.rs::impl A",
                "crates/core/src/a.rs::impl A::{header}",
                "crates/core/src/a.rs::impl A::f()",
                "crates/core/src/a.rs::impl A::{footer}",
                "src",
                "src/main.rs",
                "src/main.rs::main()",
            ]
        );
    }

    #[test]
    fn the_order_of_the_input_does_not_matter() {
        let mut reversed = sample();
        reversed.reverse();
        assert_eq!(keys(&Model::build(sample(), 1)), keys(&Model::build(reversed, 2)));
    }

    #[test]
    fn parents_and_children_agree() {
        let model = Model::build(sample(), 1);
        assert_eq!(model.root().key.as_str(), ".");
        assert!(model.root().parent.is_none());
        let root_children: Vec<_> = model.children(&model.root().key).map(|c| c.key.to_string()).collect();
        assert_eq!(root_children, ["README.md", "crates", "src"]);
        for construct in model.iter() {
            for child in &construct.children {
                assert_eq!(model.get(child).and_then(|c| c.parent.as_ref()), Some(&construct.key), "{child}");
            }
            if let Some(parent) = &construct.parent {
                assert!(model.get(parent).unwrap().children.contains(&construct.key), "{}", construct.key);
            }
        }
        let method = ConstructKey::new("crates/core/src/a.rs::impl A::f()");
        assert_eq!(model.parent_of(&method).unwrap().key.as_str(), "crates/core/src/a.rs::impl A");
        assert_eq!(model.len(), model.iter().count());
        assert!(!model.is_empty());
        assert!(model.contains(&method));
    }

    #[test]
    fn directories_files_and_constructs_know_their_kind() {
        let model = Model::build(sample(), 1);
        let kind = |key: &str| model.get(&ConstructKey::new(key)).unwrap().kind;
        assert_eq!(kind("crates/core"), ConstructKind::Directory);
        assert_eq!(kind("crates/core/Cargo.toml"), ConstructKind::File);
        assert_eq!(kind("crates/core/src/a.rs::A"), ConstructKind::Enum);
        let core = model.get(&ConstructKey::new("crates/core")).unwrap();
        assert_eq!(core.name, "core");
        assert_eq!(core.hue, Some(Hue::Directory));
        assert_eq!(
            core.children.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
            ["crates/core/Cargo.toml", "crates/core/src"]
        );
    }

    #[test]
    fn an_empty_project_is_just_its_root() {
        let model = Model::build(Vec::new(), 0);
        assert_eq!(keys(&model), ["."]);
        assert!(model.get(&ConstructKey::new("nope")).is_none());
        assert_eq!(model.children(&ConstructKey::new("nope")).count(), 0);
    }

    #[test]
    fn dot_components_in_a_path_are_dropped() {
        let model = Model::build(files(&[("./src/./a.rs", "fn a() {}\n")]), 1);
        assert!(model.contains(&ConstructKey::new("src/a.rs::a()")));
    }

    /// The checked-in showcase workspace builds, twice, to the same model.
    #[test]
    fn the_showcase_workspace_builds_deterministically() {
        fn walk(dir: &Path, root: &Path, out: &mut Vec<(PathBuf, Arc<str>)>) {
            let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
            entries.sort_by_key(|entry| entry.path());
            for entry in entries {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else if let Ok(text) = std::fs::read_to_string(&path) {
                    out.push((path.strip_prefix(root).unwrap().to_owned(), Arc::from(text)));
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/showcase");
        let mut all = Vec::new();
        walk(&root, &root, &mut all);
        assert!(all.len() > 10, "the showcase has files");
        let first = Model::build(all.clone(), 1);
        all.reverse();
        let second = Model::build(all, 2);
        assert_eq!(keys(&first), keys(&second));
        assert!(first.len() > 50, "constructs were found, not only files");
    }
}
