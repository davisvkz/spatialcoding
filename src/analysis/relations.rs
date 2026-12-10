//! Relations between constructs, derived from the edges of the canvas.
//!
//! An [`Edge`] says "a statement of file A uses something of file B". A
//! [`Relation`] says which construct uses which construct, how many places
//! the use is at, and what found it: the syntax of the files or a language
//! server. The links are not computed again: the relations are read from the
//! edges that are open, so what the canvas draws and what a list of callers
//! shows cannot disagree, and a link that was never found is not a relation.
//!
//! Three things a reader needs to tell apart:
//! - **no relation**: nothing here (not in [`RelationIndex::relations`]);
//! - **a relation with no occurrence**: the link is known but not where in the
//!   code (`occurrences` is empty), as with a link drawn to a whole file;
//! - **a relation out of the filter**: the caller's business, not this index's.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::analysis::dependencies::LinkEvidence;
use crate::edges::edge_store::{Edge, EdgeChange, EdgeKind};
use crate::edges::style::RelationshipType;
use crate::model::{ConstructKey, ConstructKind, FileConstructs};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelationKind {
    Import,
    Inherits,
    Reference,
    Renders,
}

impl From<RelationshipType> for RelationKind {
    fn from(relationship: RelationshipType) -> Self {
        match relationship {
            RelationshipType::Imports => Self::Import,
            RelationshipType::Inherits => Self::Inherits,
            RelationshipType::References => Self::Reference,
            RelationshipType::Renders => Self::Renders,
        }
    }
}

/// What found a relation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    Syntax,
    Lsp,
    /// Both found it.
    Both,
}

impl Evidence {
    fn of(evidence: LinkEvidence) -> Self {
        match evidence {
            LinkEvidence::LocalSyntax | LinkEvidence::SourceRoot => Self::Syntax,
            LinkEvidence::LanguageServer => Self::Lsp,
        }
    }

    fn join(self, other: Self) -> Self {
        if self == other { self } else { Self::Both }
    }
}

/// A place in the source construct where the use is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// The edge this comes from.
    pub edge: u64,
    /// The file node it is in.
    pub node: u64,
    /// The line, 0-based.
    pub line: usize,
    /// The name of the thing used, or the whole line when the exact name is
    /// not known; bytes of the file.
    pub bytes: Range<usize>,
    /// Whether the link goes through a barrel or a re-export.
    pub via: EdgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    /// The construct that uses.
    pub source: ConstructKey,
    /// The construct that is used.
    pub target: ConstructKey,
    pub kind: RelationKind,
    /// Where in `source` the use is; empty when the link carries no line.
    pub occurrences: Vec<Occurrence>,
    /// Every edge that says this, for the ones that carry no occurrence.
    pub edges: Vec<u64>,
    pub evidence: Evidence,
}

/// How much the map shows at a semantic level, for [`RelationIndex::aggregate_at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// The top-level folders.
    Architecture,
    /// Files.
    Package,
    /// The declarations drawn as cards (not `use`, macros, rows).
    Module,
    /// Every construct.
    Code,
}

/// A relation seen from what is visible at a level: the pair of visible ends,
/// how many relations and how many places make it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    pub source: ConstructKey,
    pub target: ConstructKey,
    pub relations: usize,
    pub occurrences: usize,
}

#[derive(Debug, Default, Clone)]
pub struct RelationIndex {
    relations: Vec<Relation>,
    parents: HashMap<ConstructKey, ConstructKey>,
    kinds: HashMap<ConstructKey, ConstructKind>,
    cycle_edges: HashSet<u64>,
    /// The relations by their ends, filed the first time someone asks who
    /// uses a construct: the canvas alone never does.
    ends: std::sync::OnceLock<Ends>,
    /// Where the relation of two constructs and a kind is.
    pairs: HashMap<(ConstructKey, ConstructKey, RelationKind), u32>,
}

/// The relations that end in a construct or inside it, by the construct and
/// by everything that holds it, and the same for where they start; each list
/// in the order of the relations.
#[derive(Debug, Default, Clone)]
struct Ends {
    by_target: HashMap<ConstructKey, Vec<u32>>,
    by_source: HashMap<ConstructKey, Vec<u32>>,
}

impl RelationIndex {
    /// Reads the relations of `edges`. `files` gives the constructs of an open
    /// file node; an edge with an end that is not open is left out, as are
    /// the edges that only exist in a Git comparison (`Deleted`) and a use of
    /// a construct by itself.
    pub fn build<'a>(
        edges: impl IntoIterator<Item = &'a Edge>,
        files: &dyn Fn(u64) -> Option<Arc<FileConstructs>>,
    ) -> Self {
        profiling::function_scope!();
        let mut index = Self::default();
        let mut known: HashMap<u64, Arc<FileConstructs>> = HashMap::new();
        let mut at: HashMap<(ConstructKey, ConstructKey, RelationKind), usize> = HashMap::new();
        let mut edges: Vec<&Edge> = edges.into_iter().filter(|e| e.change != EdgeChange::Deleted).collect();
        // The same order whatever the order the store keeps them in.
        edges.sort_by_key(|edge| edge.id);
        for edge in edges {
            let mut fetch = |node: u64| {
                if let Some(file) = known.get(&node) {
                    return Some(file.clone());
                }
                let file = files(node)?;
                index.add_file(&file);
                known.insert(node, file.clone());
                Some(file)
            };
            let (Some(source_file), Some(target_file)) = (fetch(edge.source_node), fetch(edge.target_node)) else {
                continue;
            };
            let line = edge.source_name_span.map(|name| name.line).or(edge.source_span.map(|span| span.start));
            let source = match line {
                Some(line) => source_file.innermost_at_line(line),
                None => source_file.file(),
            };
            let target = if edge.label.as_deref() == Some("file") {
                target_file.file()
            } else if let Some(name) = edge.name_span {
                target_file
                    .declared_at_line(name.line)
                    .unwrap_or_else(|| target_file.innermost_at_line(name.line))
            } else if let Some(span) = edge.target_span {
                target_file.innermost_at_line(span.start)
            } else {
                target_file.file()
            };
            if source.key == target.key {
                continue;
            }
            let kind = RelationKind::from(edge.relationship);
            let occurrence = line.map(|line| {
                let bytes = match edge.source_name_span {
                    Some(name) => source_file.byte_of(line, name.start_byte)..source_file.byte_of(line, name.end_byte),
                    None => source_file.line_bytes(line),
                };
                Occurrence { edge: edge.id, node: edge.source_node, line, bytes, via: edge.kind }
            });
            let slot = *at.entry((source.key.clone(), target.key.clone(), kind)).or_insert_with(|| {
                index.relations.push(Relation {
                    source: source.key.clone(),
                    target: target.key.clone(),
                    kind,
                    occurrences: Vec::new(),
                    edges: Vec::new(),
                    evidence: Evidence::of(edge.evidence),
                });
                index.relations.len() - 1
            });
            let relation = &mut index.relations[slot];
            relation.evidence = relation.evidence.join(Evidence::of(edge.evidence));
            relation.edges.push(edge.id);
            if let Some(occurrence) = occurrence
                && !relation.occurrences.iter().any(|known| known.node == occurrence.node && known.bytes == occurrence.bytes)
            {
                relation.occurrences.push(occurrence);
            }
        }
        index.cycle_edges = index.find_cycles();
        index.pairs = at.into_iter().map(|(pair, slot)| (pair, slot as u32)).collect();
        index
    }

    /// Files every relation under each construct that holds one of its ends,
    /// so that who uses a construct is read, not searched for.
    fn ends(&self) -> &Ends {
        self.ends.get_or_init(|| self.index_ends())
    }

    fn index_ends(&self) -> Ends {
        profiling::function_scope!();
        let (mut by_target, mut by_source): (HashMap<ConstructKey, Vec<u32>>, HashMap<ConstructKey, Vec<u32>>) = Default::default();
        // The chain of what holds a key is the same for every relation that
        // ends in it: worked out once.
        let mut chains: HashMap<&ConstructKey, Vec<ConstructKey>> = HashMap::new();
        for (at, relation) in self.relations.iter().enumerate() {
            for (end, map) in [(&relation.target, &mut by_target), (&relation.source, &mut by_source)] {
                let chain = chains.entry(end).or_insert_with(|| {
                    let mut chain = vec![end.clone()];
                    let mut current = end.as_str();
                    while let Some(parent) = self.parent_str(current) {
                        chain.push(self.parents.get(current).cloned().unwrap_or_else(|| ConstructKey::new(parent)));
                        current = parent;
                    }
                    chain
                });
                for holder in chain.iter() {
                    map.entry(holder.clone()).or_default().push(at as u32);
                }
            }
        }
        Ends { by_target, by_source }
    }

    fn add_file(&mut self, file: &FileConstructs) {
        for construct in file.all() {
            self.kinds.insert(construct.key.clone(), construct.kind);
            if let Some(parent) = &construct.parent {
                self.parents.insert(construct.key.clone(), parent.clone());
            }
        }
    }

    pub fn relations(&self) -> &[Relation] {
        &self.relations
    }

    pub fn len(&self) -> usize {
        self.relations.len()
    }

    pub fn is_empty(&self) -> bool {
        self.relations.is_empty()
    }

    /// The relation from `source` to `target` of a kind, if there is one.
    pub fn between(&self, source: &ConstructKey, target: &ConstructKey, kind: RelationKind) -> Option<&Relation> {
        self.pairs.get(&(source.clone(), target.clone(), kind)).map(|&at| &self.relations[at as usize])
    }

    /// The text of the key of what holds `key`, without making a key of it.
    fn parent_str<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        if let Some(parent) = self.parents.get(key) {
            return Some(parent.as_str());
        }
        if key.contains("::") {
            return None;
        }
        match key {
            ConstructKey::ROOT => None,
            path => Some(path.rsplit_once('/').map_or(ConstructKey::ROOT, |(directory, _)| directory)),
        }
    }

    /// The construct that holds `key`: the one it is in, or for a file the
    /// directory, and for a directory the one above (`.` at the top).
    pub fn parent_of(&self, key: &ConstructKey) -> Option<ConstructKey> {
        if let Some(parent) = self.parents.get(key) {
            return Some(parent.clone());
        }
        if !key.is_path() {
            return None;
        }
        match key.as_str() {
            ConstructKey::ROOT => None,
            path => Some(match path.rsplit_once('/') {
                Some((directory, _)) => ConstructKey::new(directory),
                None => ConstructKey::new(ConstructKey::ROOT),
            }),
        }
    }

    /// Whether `key` is a construct of a file this index has read.
    pub fn knows(&self, key: &ConstructKey) -> bool {
        self.kinds.contains_key(key)
    }

    /// Whether `key` is `container` or inside it.
    pub fn is_within(&self, key: &ConstructKey, container: &ConstructKey) -> bool {
        self.holds(container.as_str(), key.as_str())
    }

    fn holds(&self, container: &str, key: &str) -> bool {
        let mut at = Some(key);
        while let Some(current) = at {
            if current == container {
                return true;
            }
            at = self.parent_str(current);
        }
        false
    }

    /// The step up from `key`, as [`parent_of`](Self::parent_of), for a
    /// caller that climbs without keeping the keys.
    pub fn parent_text<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        self.parent_str(key)
    }

    /// Whether `key` (its text) is a construct of a file this index has read.
    pub fn knows_text(&self, key: &str) -> bool {
        self.kinds.contains_key(key)
    }

    /// Who uses `key`, or anything inside it, from outside it.
    pub fn inbound(&self, key: &ConstructKey) -> Vec<&Relation> {
        let ending = self.ends().by_target.get(key).map_or(&[][..], Vec::as_slice);
        ending.iter().map(|&at| &self.relations[at as usize]).filter(|r| !self.is_within(&r.source, key)).collect()
    }

    /// What `key`, or anything inside it, uses outside of it.
    pub fn outbound(&self, key: &ConstructKey) -> Vec<&Relation> {
        let starting = self.ends().by_source.get(key).map_or(&[][..], Vec::as_slice);
        starting.iter().map(|&at| &self.relations[at as usize]).filter(|r| !self.is_within(&r.target, key)).collect()
    }

    /// The ends of every relation taken to what `visible` says stands for
    /// them (`None`: not shown, the relation is left out). Relations whose two
    /// ends become the same are dropped. In a stable order.
    pub fn aggregate(&self, visible: &dyn Fn(&ConstructKey) -> Option<ConstructKey>) -> Vec<Aggregate> {
        let mut pairs: HashMap<(ConstructKey, ConstructKey), (usize, usize)> = HashMap::new();
        for relation in &self.relations {
            let (Some(source), Some(target)) = (visible(&relation.source), visible(&relation.target)) else {
                continue;
            };
            if source == target {
                continue;
            }
            let entry = pairs.entry((source, target)).or_default();
            entry.0 += 1;
            entry.1 += relation.occurrences.len();
        }
        let mut out: Vec<Aggregate> = pairs
            .into_iter()
            .map(|((source, target), (relations, occurrences))| Aggregate { source, target, relations, occurrences })
            .collect();
        out.sort_by(|a, b| (&a.source, &a.target).cmp(&(&b.source, &b.target)));
        out
    }

    /// [`aggregate`](Self::aggregate) at what a semantic level shows.
    pub fn aggregate_at(&self, level: Level) -> Vec<Aggregate> {
        self.aggregate(&|key| Some(self.lift(key, level)))
    }

    /// The construct that stands for `key` at `level`.
    pub fn lift(&self, key: &ConstructKey, level: Level) -> ConstructKey {
        match level {
            Level::Code => key.clone(),
            Level::Package => ConstructKey::new(key.file_part()),
            Level::Architecture => {
                let file = key.file_part();
                match file.split_once('/') {
                    Some((top, _)) => ConstructKey::new(top),
                    None => ConstructKey::new(ConstructKey::ROOT),
                }
            }
            Level::Module => {
                let mut current = key.clone();
                while matches!(
                    self.kinds.get(&current),
                    Some(
                        ConstructKind::Import
                            | ConstructKind::Macro
                            | ConstructKind::InnerAttribute
                            | ConstructKind::AssociatedType
                            | ConstructKind::Header
                            | ConstructKind::Footer
                    )
                ) {
                    match self.parents.get(&current) {
                        Some(parent) => current = parent.clone(),
                        None => break,
                    }
                }
                current
            }
        }
    }

    /// The edges that sit on a cycle between constructs: a use that leads
    /// back to where it started (`a` calls `b` which calls `a`).
    pub fn cycle_edges(&self) -> &HashSet<u64> {
        &self.cycle_edges
    }

    fn find_cycles(&self) -> HashSet<u64> {
        let mut ids: HashMap<&ConstructKey, usize> = HashMap::new();
        for relation in &self.relations {
            let next = ids.len();
            ids.entry(&relation.source).or_insert(next);
            let next = ids.len();
            ids.entry(&relation.target).or_insert(next);
        }
        let mut graph: Vec<Vec<usize>> = vec![Vec::new(); ids.len()];
        for relation in &self.relations {
            graph[ids[&relation.source]].push(ids[&relation.target]);
        }
        let component = strongly_connected(&graph);
        let mut size: HashMap<usize, usize> = HashMap::new();
        for &c in &component {
            *size.entry(c).or_default() += 1;
        }
        self.relations
            .iter()
            .filter(|r| {
                let (from, to) = (ids[&r.source], ids[&r.target]);
                component[from] == component[to] && size[&component[from]] > 1
            })
            .flat_map(|r| r.edges.iter().copied())
            .collect()
    }
}

/// The strongly connected component of each node (Tarjan, without recursion).
fn strongly_connected(graph: &[Vec<usize>]) -> Vec<usize> {
    let n = graph.len();
    let (mut index, mut low) = (vec![usize::MAX; n], vec![0; n]);
    let (mut on_stack, mut component) = (vec![false; n], vec![usize::MAX; n]);
    let (mut stack, mut next, mut components) = (Vec::new(), 0, 0);
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work = vec![(root, 0usize)];
        while let Some((node, child)) = work.pop() {
            if child == 0 {
                index[node] = next;
                low[node] = next;
                next += 1;
                stack.push(node);
                on_stack[node] = true;
            }
            if child < graph[node].len() {
                work.push((node, child + 1));
                let to = graph[node][child];
                if index[to] == usize::MAX {
                    work.push((to, 0));
                } else if on_stack[to] {
                    low[node] = low[node].min(index[to]);
                }
            } else {
                if low[node] == index[node] {
                    while let Some(top) = stack.pop() {
                        on_stack[top] = false;
                        component[top] = components;
                        if top == node {
                            break;
                        }
                    }
                    components += 1;
                }
                if let Some(&(parent, _)) = work.last() {
                    low[parent] = low[parent].min(low[node]);
                }
            }
        }
    }
    component
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::analysis::dependencies::LineSpan;
    use crate::edges::edge_store::{EdgeStore, NameSpan};

    const CALLER: &str = "use crate::b;\n\nfn run() {\n    b::work();\n    b::work();\n}\n\nfn other() {\n    b::work();\n}\n";
    const CALLEE: &str = "pub struct S {\n    n: u8,\n}\n\nimpl S {\n    pub fn work() {}\n}\n";

    fn file(path: &str, text: &str) -> Arc<FileConstructs> {
        Arc::new(FileConstructs::new(Path::new(path), text))
    }

    fn files() -> impl Fn(u64) -> Option<Arc<FileConstructs>> {
        let a = file("a.rs", CALLER);
        let b = file("b.rs", CALLEE);
        move |node| match node {
            1 => Some(a.clone()),
            2 => Some(b.clone()),
            _ => None,
        }
    }

    /// A usage of `work` on `line` of a.rs, defined on line 5 of b.rs.
    fn uses_work(store: &mut EdgeStore, line: usize, evidence: LinkEvidence) -> u64 {
        let id = store.add_full(
            1,
            2,
            Some("method".into()),
            Some("function".into()),
            Some(LineSpan { start: line, end: line }),
            Some(LineSpan { start: 5, end: 5 }),
            Some(NameSpan { line: 5, start_byte: 11, end_byte: 15 }),
            Some(NameSpan { line, start_byte: 7, end_byte: 11 }),
            EdgeKind::Direct,
        );
        store.set_evidence(id, evidence);
        id
    }

    fn key(text: &str) -> ConstructKey {
        ConstructKey::new(text)
    }

    /// What `inbound` and `outbound` answered when they looked at every
    /// relation: the index must answer the same, in the same order.
    #[test]
    fn who_uses_a_construct_is_read_from_the_index_as_a_scan_would_find_it() {
        let files: Vec<Arc<FileConstructs>> = [("src/a.rs", CALLER), ("src/deep/b.rs", CALLEE), ("c.rs", CALLER), ("src/deep/d.rs", CALLEE)]
            .into_iter()
            .map(|(path, text)| file(path, text))
            .collect();
        let mut store = EdgeStore::default();
        for (source, target) in [(1u64, 2u64), (3, 2), (1, 4), (3, 4), (2, 1), (4, 3)] {
            for line in [0usize, 3, 4, 8] {
                let target_line = [0usize, 1, 5][line % 3];
                store.add_full(
                    source,
                    target,
                    None,
                    None,
                    Some(LineSpan { start: line, end: line }),
                    Some(LineSpan { start: target_line, end: target_line }),
                    Some(NameSpan { line: target_line, start_byte: 0, end_byte: 2 }),
                    Some(NameSpan { line, start_byte: 0, end_byte: 2 }),
                    EdgeKind::Direct,
                );
            }
        }
        let index = RelationIndex::build(store.all_edges(), &|node| files.get(node as usize - 1).cloned());
        assert!(index.len() > 10, "{}", index.len());
        let mut asked: Vec<ConstructKey> = [".", "src", "src/deep", "src/a.rs", "c.rs", "nowhere", "src/a.rs::nothing()"].into_iter().map(key).collect();
        asked.extend(files.iter().flat_map(|file| file.all().iter().map(|construct| construct.key.clone())));
        let mut some = 0;
        for key in &asked {
            let scan = |inside_is_target: bool| -> Vec<&Relation> {
                index
                    .relations()
                    .iter()
                    .filter(|r| {
                        let (inside, outside) = if inside_is_target { (&r.target, &r.source) } else { (&r.source, &r.target) };
                        index.is_within(inside, key) && !index.is_within(outside, key)
                    })
                    .collect()
            };
            assert_eq!(index.inbound(key), scan(true), "who uses {key}");
            assert_eq!(index.outbound(key), scan(false), "what {key} uses");
            some += index.inbound(key).len() + index.outbound(key).len();
        }
        assert!(some > 20, "the questions had answers: {some}");
        for relation in index.relations() {
            assert_eq!(index.between(&relation.source, &relation.target, relation.kind), Some(relation));
        }
        assert_eq!(index.between(&key("src/a.rs"), &key("c.rs::run()"), RelationKind::Renders), None);
    }

    #[test]
    fn a_use_becomes_a_relation_between_the_construct_that_uses_and_the_one_used() {
        let mut store = EdgeStore::default();
        let id = uses_work(&mut store, 3, LinkEvidence::LanguageServer);
        let index = RelationIndex::build(store.all_edges(), &files());
        assert_eq!(index.len(), 1);
        let relation = &index.relations()[0];
        assert_eq!(relation.source, key("a.rs::run()"));
        assert_eq!(relation.target, key("b.rs::impl S::work()"));
        assert_eq!((relation.kind, relation.evidence), (RelationKind::Reference, Evidence::Lsp));
        assert_eq!(relation.edges, [id]);
        let at = &relation.occurrences[0];
        assert_eq!((at.node, at.line, at.edge), (1, 3, id));
        assert_eq!(&CALLER[at.bytes.clone()], "work", "the name that is used");
    }

    #[test]
    fn a_use_inside_one_file_is_a_relation_but_a_use_of_itself_is_not() {
        let mut store = EdgeStore::default();
        // In a.rs, other() (line 8) uses run(), declared on line 2; and
        // run() (line 3) uses itself.
        let mut inner = |line: usize| {
            store.add_full(
                1,
                1,
                Some("function".into()),
                Some("function".into()),
                Some(LineSpan { start: line, end: line }),
                Some(LineSpan { start: 2, end: 5 }),
                Some(NameSpan { line: 2, start_byte: 3, end_byte: 6 }),
                Some(NameSpan { line, start_byte: 4, end_byte: 7 }),
                EdgeKind::Direct,
            )
        };
        let other_uses_run = inner(8);
        inner(3);
        assert_eq!(store.all_edges().count(), 0, "no edge between files");
        let index = RelationIndex::build(store.relation_edges(), &files());
        assert_eq!(index.len(), 1, "the use of run() by itself is no relation");
        let callers: Vec<_> = index.inbound(&key("a.rs::run()")).iter().map(|relation| relation.source.clone()).collect();
        assert_eq!(callers, [key("a.rs::other()")]);
        assert_eq!(index.relations()[0].edges, [other_uses_run]);
    }

    #[test]
    fn several_uses_of_the_same_thing_are_one_relation_with_its_places() {
        let mut store = EdgeStore::default();
        uses_work(&mut store, 3, LinkEvidence::LanguageServer);
        uses_work(&mut store, 4, LinkEvidence::LanguageServer);
        uses_work(&mut store, 8, LinkEvidence::LanguageServer);
        let index = RelationIndex::build(store.all_edges(), &files());
        assert_eq!(index.len(), 2, "run() and other() each use it");
        let from_run = index.between(&key("a.rs::run()"), &key("b.rs::impl S::work()"), RelationKind::Reference).unwrap();
        assert_eq!(from_run.occurrences.iter().map(|o| o.line).collect::<Vec<_>>(), [3, 4]);
        assert_eq!(from_run.edges.len(), 2);
        let from_other = index.between(&key("a.rs::other()"), &key("b.rs::impl S::work()"), RelationKind::Reference).unwrap();
        assert_eq!(from_other.occurrences.len(), 1);
    }

    #[test]
    fn what_found_a_relation_is_kept_and_joined() {
        let mut store = EdgeStore::default();
        // A local import of a file: the use is on line 0, the target is the whole file.
        let import = store.add_full(
            1, 2, Some("file".into()), None,
            Some(LineSpan { start: 0, end: 0 }), Some(LineSpan { start: 0, end: 0 }),
            None, Some(NameSpan { line: 0, start_byte: 10, end_byte: 11 }), EdgeKind::Direct,
        );
        store.set_relationship(import, RelationshipType::Imports);
        let index = RelationIndex::build(store.all_edges(), &files());
        let relation = &index.relations()[0];
        assert_eq!((relation.source.as_str(), relation.target.as_str()), ("a.rs::import.1", "b.rs"));
        assert_eq!((relation.kind, relation.evidence), (RelationKind::Import, Evidence::Syntax));

        // The same use found by the syntax and by the server is `Both`.
        let mut both = EdgeStore::default();
        uses_work(&mut both, 3, LinkEvidence::LocalSyntax);
        uses_work(&mut both, 3, LinkEvidence::LanguageServer);
        let index = RelationIndex::build(both.all_edges(), &files());
        assert_eq!(index.len(), 1);
        assert_eq!(index.relations()[0].evidence, Evidence::Both);
        assert_eq!(index.relations()[0].occurrences.len(), 1, "one place, found twice");
        assert_eq!(index.relations()[0].edges.len(), 2);
    }

    #[test]
    fn a_link_with_no_line_is_a_relation_with_no_occurrence_and_a_missing_one_is_not_there() {
        let mut store = EdgeStore::default();
        let id = store.add(1, 2, Some("file".into()));
        let index = RelationIndex::build(store.all_edges(), &files());
        let relation = &index.relations()[0];
        assert_eq!((relation.source.as_str(), relation.target.as_str()), ("a.rs", "b.rs"));
        assert!(relation.occurrences.is_empty(), "known, but not where");
        assert_eq!(relation.edges, [id]);
        assert!(index.between(&key("b.rs"), &key("a.rs"), RelationKind::Reference).is_none(), "nothing the other way");
        assert!(RelationIndex::build(EdgeStore::default().all_edges(), &files()).is_empty());
    }

    #[test]
    fn git_only_links_closed_files_and_a_use_of_itself_are_not_relations() {
        let mut store = EdgeStore::default();
        let deleted = uses_work(&mut store, 3, LinkEvidence::LocalSyntax);
        store.set_change(deleted, EdgeChange::Deleted);
        store.add(1, 99, Some("file".into()));
        store.add(99, 1, Some("file".into()));
        // `run` uses itself.
        store.add_full(
            1, 1, Some("function".into()), None,
            Some(LineSpan { start: 3, end: 3 }), Some(LineSpan { start: 2, end: 5 }),
            Some(NameSpan { line: 2, start_byte: 3, end_byte: 6 }), None, EdgeKind::Direct,
        );
        let index = RelationIndex::build(store.all_edges(), &files());
        assert!(index.is_empty(), "{:?}", index.relations());
    }

    #[test]
    fn who_uses_a_construct_includes_what_is_inside_it_and_leaves_out_what_is_internal() {
        let mut store = EdgeStore::default();
        uses_work(&mut store, 3, LinkEvidence::LanguageServer);
        uses_work(&mut store, 8, LinkEvidence::LanguageServer);
        let index = RelationIndex::build(store.all_edges(), &files());
        let method = key("b.rs::impl S::work()");
        let callers = |of: &ConstructKey| index.inbound(of).iter().map(|r| r.source.to_string()).collect::<Vec<_>>();
        assert_eq!(callers(&method), ["a.rs::run()", "a.rs::other()"]);
        assert_eq!(callers(&key("b.rs::impl S")), ["a.rs::run()", "a.rs::other()"], "the impl holds the method");
        assert_eq!(callers(&key("b.rs")), ["a.rs::run()", "a.rs::other()"]);
        assert_eq!(callers(&key(".")).len(), 0, "the root holds both ends: nothing crosses it");
        assert_eq!(callers(&key("b.rs::S")).len(), 0, "the struct does not hold the method");
        // What `run` and the whole of a.rs depend on.
        let depends = |of: &ConstructKey| index.outbound(of).iter().map(|r| r.target.to_string()).collect::<Vec<_>>();
        assert_eq!(depends(&key("a.rs::run()")), ["b.rs::impl S::work()"]);
        assert_eq!(depends(&key("a.rs")).len(), 2);
        assert!(index.is_within(&method, &key("b.rs")) && index.is_within(&method, &key(".")));
        assert!(!index.is_within(&key("a.rs"), &key("b.rs")));
    }

    #[test]
    fn a_relation_is_seen_at_what_each_level_shows() {
        let mut store = EdgeStore::default();
        uses_work(&mut store, 3, LinkEvidence::LanguageServer);
        let import = store.add_full(
            1, 2, Some("file".into()), None,
            Some(LineSpan { start: 0, end: 0 }), None, None, None, EdgeKind::Direct,
        );
        store.set_relationship(import, RelationshipType::Imports);
        let index = RelationIndex::build(store.all_edges(), &files());
        let at = |level| {
            index
                .aggregate_at(level)
                .into_iter()
                .map(|a| (a.source.to_string(), a.target.to_string(), a.relations, a.occurrences))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            at(Level::Code),
            [
                ("a.rs::import.1".into(), "b.rs".into(), 1, 1),
                ("a.rs::run()".into(), "b.rs::impl S::work()".into(), 1, 1),
            ],
            "construct to construct"
        );
        // At Module the import is not a card: it stands for the file.
        assert_eq!(
            at(Level::Module),
            [("a.rs".into(), "b.rs".into(), 1, 1), ("a.rs::run()".into(), "b.rs::impl S::work()".into(), 1, 1)]
        );
        // At Package and Architecture only the files and the folders are left.
        assert_eq!(at(Level::Package), [("a.rs".into(), "b.rs".into(), 2, 2)], "both relations make one wire");
        assert_eq!(at(Level::Architecture), []);
    }

    #[test]
    fn the_top_level_folders_are_what_architecture_shows() {
        let mut store = EdgeStore::default();
        store.add(1, 2, Some("file".into()));
        let a = file("src/a.rs", CALLER);
        let b = file("crates/core/b.rs", CALLEE);
        let lookup = move |node: u64| match node {
            1 => Some(a.clone()),
            2 => Some(b.clone()),
            _ => None,
        };
        let index = RelationIndex::build(store.all_edges(), &lookup);
        let pairs: Vec<_> = index
            .aggregate_at(Level::Architecture)
            .into_iter()
            .map(|a| (a.source.to_string(), a.target.to_string()))
            .collect();
        assert_eq!(pairs, [("src".to_owned(), "crates".to_owned())]);
        assert_eq!(index.parent_of(&key("crates/core/b.rs")), Some(key("crates/core")));
        assert_eq!(index.parent_of(&key("crates")), Some(key(".")));
        assert_eq!(index.parent_of(&key(".")), None);
    }

    #[test]
    fn constructs_that_use_each_other_are_a_cycle_and_a_chain_is_not() {
        let text = "fn extract() {\n    repeat();\n}\n\nfn repeat() {\n    extract();\n}\n\nfn leaf() {}\n\nfn top() {\n    leaf();\n}\n";
        let all = file("lit.rs", text);
        let lookup = move |_: u64| Some(all.clone());
        let mut store = EdgeStore::default();
        let mut call = |from_line: usize, to_line: usize| {
            store.add_full(
                1, 1, Some("function".into()), None,
                Some(LineSpan { start: from_line, end: from_line }), Some(LineSpan { start: to_line, end: to_line + 2 }),
                Some(NameSpan { line: to_line, start_byte: 3, end_byte: 9 }),
                Some(NameSpan { line: from_line, start_byte: 4, end_byte: 10 }), EdgeKind::Direct,
            )
        };
        let (a_to_b, b_to_a, top_to_leaf) = (call(1, 4), call(5, 0), call(11, 8));
        let index = RelationIndex::build(store.relation_edges(), &lookup);
        assert_eq!(index.len(), 3);
        let cycle = index.cycle_edges();
        assert!(cycle.contains(&a_to_b) && cycle.contains(&b_to_a));
        assert!(!cycle.contains(&top_to_leaf), "a one-way chain is not a cycle");
        assert_eq!(cycle.len(), 2);
    }

    #[test]
    fn the_same_edges_give_the_same_relations_in_any_order() {
        let mut store = EdgeStore::default();
        for line in [3, 4, 8] {
            uses_work(&mut store, line, LinkEvidence::LanguageServer);
        }
        let first = RelationIndex::build(store.all_edges(), &files());
        let mut reversed: Vec<&Edge> = store.all_edges().collect();
        reversed.reverse();
        let second = RelationIndex::build(reversed, &files());
        assert_eq!(first.relations(), second.relations());
    }
}
