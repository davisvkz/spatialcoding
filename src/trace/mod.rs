//! The trace tray's model: what a construct is used by (its callers), what it
//! uses (its dependencies), the trail of constructs followed so far and the
//! places in the code that make each link.
//!
//! Everything here reads the [`RelationIndex`] and the constructs of the open
//! files; nothing draws and nothing asks a language server. The tray is the
//! reading of what the map already knows, so it only knows about the files
//! that are open on the canvas and says so.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use crate::analysis::relations::{Level, Relation, RelationIndex};
use crate::model::{Access, Construct, ConstructKey, ConstructKind, FileConstructs};

/// Which side of a construct the tray lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Who uses it, shown on the left.
    Callers,
    /// What it uses, shown on the right.
    Dependencies,
}

impl Direction {
    pub fn flip(self) -> Self {
        match self {
            Self::Callers => Self::Dependencies,
            Self::Dependencies => Self::Callers,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Callers => "Callers",
            Self::Dependencies => "Dependencies",
        }
    }
}

/// How much room the tray takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMode {
    Docked,
    Maximized,
    Minimized,
}

/// Which members of the traced construct are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Members {
    /// Only the ones that take part in the relation being read.
    Connected,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// As they are in the file.
    Source,
    /// Public first.
    Access,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fold {
    Open,
    /// A card shows only its header.
    Folded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signatures {
    /// A signature for the long cards and the ones out of the relation.
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub members: Members,
    pub order: Order,
    pub traced: Fold,
    pub connected: Fold,
    pub signatures: Signatures,
}

impl Default for Options {
    fn default() -> Self {
        Self { members: Members::Connected, order: Order::Source, traced: Fold::Open, connected: Fold::Open, signatures: Signatures::Auto }
    }
}

/// One construct of the trail and how it was reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub key: ConstructKey,
    /// `None` for the first one; otherwise whether this is a caller or a
    /// dependency of the step before it.
    pub via: Option<Direction>,
}

/// Where the tray is: a point of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub trail: Vec<Step>,
    /// The step being read, an index of `trail`.
    pub primary: usize,
    pub direction: Direction,
    /// The caller or dependency picked in the column: the relative focus.
    pub focus: Option<ConstructKey>,
    /// The construct the frame was widened from, kept in view.
    pub scope: Option<ConstructKey>,
    /// Which place of the perspective is current, 0-based.
    pub call_site: usize,
}

impl Frame {
    pub fn primary_key(&self) -> &ConstructKey {
        &self.trail[self.primary].key
    }
}

/// The trail, its history and how the tray is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceState {
    history: Vec<Frame>,
    cursor: usize,
    pub options: Options,
    pub tray: TrayMode,
    /// The height of the docked tray.
    pub height: f32,
}

pub const DEFAULT_HEIGHT: f32 = 300.0;

impl TraceState {
    pub fn new(key: ConstructKey, direction: Direction) -> Self {
        Self {
            history: vec![Frame { trail: vec![Step { key, via: None }], primary: 0, direction, focus: None, scope: None, call_site: 0 }],
            cursor: 0,
            options: Options::default(),
            tray: TrayMode::Docked,
            height: DEFAULT_HEIGHT,
        }
    }

    pub fn frame(&self) -> &Frame {
        &self.history[self.cursor]
    }

    fn frame_mut(&mut self) -> &mut Frame {
        &mut self.history[self.cursor]
    }

    pub fn primary(&self) -> &ConstructKey {
        self.frame().primary_key()
    }

    pub fn direction(&self) -> Direction {
        self.frame().direction
    }

    /// 1-based position in the history and its length, for "3/3".
    pub fn position(&self) -> (usize, usize) {
        (self.cursor + 1, self.history.len())
    }

    /// Makes `frame` the current one, dropping what could be gone forward to.
    fn commit(&mut self, frame: Frame) {
        if *self.frame() == frame {
            return;
        }
        self.history.truncate(self.cursor + 1);
        self.history.push(frame);
        self.cursor = self.history.len() - 1;
    }

    /// Starts a new trail at `key`.
    pub fn explore(&mut self, key: ConstructKey, direction: Direction) {
        self.commit(Frame { trail: vec![Step { key, via: None }], primary: 0, direction, focus: None, scope: None, call_site: 0 });
    }

    pub fn set_direction(&mut self, direction: Direction) {
        let mut frame = self.frame().clone();
        frame.direction = direction;
        frame.focus = None;
        frame.call_site = 0;
        self.commit(frame);
    }

    /// Picks (or lets go of) the caller or dependency the tray is read
    /// through. Not a step of the history: it changes what is shown of this one.
    pub fn select(&mut self, key: Option<ConstructKey>) {
        let frame = self.frame_mut();
        if frame.focus != key {
            frame.focus = key;
            frame.call_site = 0;
        }
    }

    /// Lets go of the relative focus. False when there was none.
    pub fn release_focus(&mut self) -> bool {
        if self.frame().focus.is_none() {
            return false;
        }
        self.select(None);
        true
    }

    /// Moves the picked row by `delta` in `rows`, starting at the first (or
    /// the last) when nothing is picked.
    pub fn move_row(&mut self, rows: &[ConstructKey], delta: i32) {
        if rows.is_empty() {
            return;
        }
        let at = self.frame().focus.as_ref().and_then(|focus| rows.iter().position(|row| row == focus));
        let next = match (at, delta >= 0) {
            (Some(at), _) => (at as i64 + i64::from(delta)).clamp(0, rows.len() as i64 - 1) as usize,
            (None, true) => 0,
            (None, false) => rows.len() - 1,
        };
        self.select(Some(rows[next].clone()));
    }

    /// Follows the picked caller or dependency: it becomes the step being
    /// read and what was ahead of it on the trail is dropped.
    pub fn step_into(&mut self) -> bool {
        let Some(focus) = self.frame().focus.clone() else { return false };
        let mut frame = self.frame().clone();
        frame.trail.truncate(frame.primary + 1);
        frame.trail.push(Step { key: focus, via: Some(frame.direction) });
        frame.primary = frame.trail.len() - 1;
        frame.focus = None;
        frame.scope = None;
        frame.call_site = 0;
        self.commit(frame);
        true
    }

    pub fn can_step_back(&self) -> bool {
        self.frame().primary > 0
    }

    pub fn can_step_forward(&self) -> bool {
        self.frame().primary + 1 < self.frame().trail.len()
    }

    /// Reads the step before the current one again.
    pub fn step_back(&mut self) -> bool {
        self.move_primary(-1)
    }

    pub fn step_forward(&mut self) -> bool {
        self.move_primary(1)
    }

    fn move_primary(&mut self, delta: i64) -> bool {
        let to = self.frame().primary as i64 + delta;
        if to < 0 {
            return false;
        }
        self.step_to(to as usize)
    }

    /// Reads step `index` of the trail.
    pub fn step_to(&mut self, index: usize) -> bool {
        if index >= self.frame().trail.len() {
            return false;
        }
        let mut frame = self.frame().clone();
        frame.primary = index;
        frame.focus = None;
        frame.scope = None;
        frame.call_site = 0;
        self.commit(frame);
        true
    }

    pub fn can_go_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.cursor + 1 < self.history.len()
    }

    /// The history, not the trail: where the tray was before.
    pub fn go_back(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.cursor -= 1;
        true
    }

    pub fn go_forward(&mut self) -> bool {
        if !self.can_go_forward() {
            return false;
        }
        self.cursor += 1;
        true
    }

    /// Reads the construct that holds the current step instead, keeping the
    /// step in view.
    pub fn widen(&mut self, to: ConstructKey) {
        let mut frame = self.frame().clone();
        let at = frame.primary;
        let old = std::mem::replace(&mut frame.trail[at].key, to);
        frame.scope = Some(old);
        frame.focus = None;
        frame.call_site = 0;
        self.commit(frame);
    }

    /// Moves the current place of the perspective by `delta` out of `count`,
    /// round the ends. Returns the new index.
    pub fn step_call_site(&mut self, delta: i64, count: usize) -> usize {
        let frame = self.frame_mut();
        if count == 0 {
            frame.call_site = 0;
        } else {
            frame.call_site = (frame.call_site as i64 + delta).rem_euclid(count as i64) as usize;
        }
        frame.call_site
    }

    /// What the tray reads the places of: the picked caller or dependency, or
    /// else the step before, seen from the current one.
    pub fn perspective(&self) -> Option<(ConstructKey, Direction)> {
        let frame = self.frame();
        if let Some(focus) = &frame.focus {
            return Some((focus.clone(), frame.direction));
        }
        let step = &frame.trail[frame.primary];
        let previous = frame.trail.get(frame.primary.checked_sub(1)?)?;
        // The step was a dependency of the one before it: that one is its caller.
        Some((previous.key.clone(), step.via?.flip()))
    }
}

/// What the tray can see: the relations and the constructs of the open files.
pub struct Scene<'a> {
    relations: &'a RelationIndex,
    /// By the key of the file.
    files: HashMap<String, (u64, Arc<FileConstructs>)>,
}

impl<'a> Scene<'a> {
    pub fn new(relations: &'a RelationIndex, files: impl IntoIterator<Item = (u64, Arc<FileConstructs>)>) -> Self {
        let files = files.into_iter().map(|(node, constructs)| (constructs.file().key.as_str().to_owned(), (node, constructs))).collect();
        Self { relations, files }
    }

    pub fn relations(&self) -> &RelationIndex {
        self.relations
    }

    /// How many files the tray reads from.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn construct(&self, key: &ConstructKey) -> Option<&Construct> {
        self.files.get(key.file_part())?.1.get(key)
    }

    /// The file node a construct is in.
    pub fn node_of(&self, key: &ConstructKey) -> Option<u64> {
        self.files.get(key.file_part()).map(|(node, _)| *node)
    }

    pub fn file(&self, key: &ConstructKey) -> Option<&Arc<FileConstructs>> {
        self.files.get(key.file_part()).map(|(_, constructs)| constructs)
    }

    /// Whether the tray can read `key`: a construct or a file that is open, or
    /// a directory holding open files.
    pub fn knows(&self, key: &ConstructKey) -> bool {
        if key.is_path() { self.is_directory(key) || self.files.contains_key(key.as_str()) } else { self.construct(key).is_some() }
    }

    fn is_directory(&self, key: &ConstructKey) -> bool {
        let prefix = key.as_str();
        prefix == ConstructKey::ROOT || self.files.keys().any(|file| file.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')))
    }

    /// The name a construct is known by.
    pub fn name(&self, key: &ConstructKey) -> String {
        match self.construct(key) {
            Some(construct) if matches!(construct.kind, ConstructKind::File) => key.as_str().rsplit('/').next().unwrap_or(key.as_str()).to_owned(),
            Some(construct) => construct.name.clone(),
            None => key.as_str().rsplit('/').next().unwrap_or(key.as_str()).to_owned(),
        }
    }

    /// The relations of `primary` in `direction`, with the end that is inside
    /// `primary` and the one outside.
    fn links(&self, primary: &ConstructKey, direction: Direction) -> Vec<(&Relation, &ConstructKey, &ConstructKey)> {
        match direction {
            Direction::Callers => self.relations.inbound(primary).into_iter().map(|r| (r, &r.target, &r.source)).collect(),
            Direction::Dependencies => self.relations.outbound(primary).into_iter().map(|r| (r, &r.source, &r.target)).collect(),
        }
    }
}

/// One caller or dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub key: ConstructKey,
    /// Places in the code that make the link.
    pub calls: usize,
    /// Relations behind it; a link may have no place to point at.
    pub links: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGroup {
    pub file: String,
    pub calls: usize,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirGroup {
    pub dir: String,
    pub calls: usize,
    pub files: Vec<FileGroup>,
}

/// The callers or dependencies of `primary`, directory by directory, file by
/// file.
pub fn connected(scene: &Scene, primary: &ConstructKey, direction: Direction) -> Vec<DirGroup> {
    let mut items: BTreeMap<ConstructKey, (usize, usize)> = BTreeMap::new();
    for (relation, _, outer) in scene.links(primary, direction) {
        let key = scene.relations.lift(outer, Level::Module);
        let entry = items.entry(key).or_default();
        entry.0 += relation.occurrences.len();
        entry.1 += 1;
    }
    let mut dirs: BTreeMap<String, BTreeMap<String, Vec<Item>>> = BTreeMap::new();
    for (key, (calls, links)) in items {
        let file = key.file_part().to_owned();
        let dir = file.rsplit_once('/').map_or(ConstructKey::ROOT, |(dir, _)| dir).to_owned();
        dirs.entry(dir).or_default().entry(file).or_default().push(Item { key, calls, links });
    }
    dirs.into_iter()
        .map(|(dir, files)| {
            let files: Vec<FileGroup> = files
                .into_iter()
                .map(|(file, mut items)| {
                    items.sort_by_key(|item| (line_of(scene, &item.key), item.key.clone()));
                    FileGroup { file, calls: items.iter().map(|item| item.calls).sum(), items }
                })
                .collect();
            DirGroup { dir, calls: files.iter().map(|file| file.calls).sum(), files }
        })
        .collect()
}

fn line_of(scene: &Scene, key: &ConstructKey) -> usize {
    scene.construct(key).map_or(0, |construct| construct.lines.start)
}

/// The keys of the items in the order the column shows them.
pub fn rows(groups: &[DirGroup]) -> Vec<ConstructKey> {
    groups.iter().flat_map(|dir| dir.files.iter().flat_map(|file| file.items.iter().map(|item| item.key.clone()))).collect()
}

/// Places and items in all the groups.
pub fn totals(groups: &[DirGroup]) -> (usize, usize) {
    let items = groups.iter().map(|dir| dir.files.iter().map(|file| file.items.len()).sum::<usize>()).sum();
    (groups.iter().map(|dir| dir.calls).sum(), items)
}

/// The parts of `primary`: a file's or a type's constructs, a directory's open
/// files. Empty for a construct with nothing in it.
pub fn members(scene: &Scene, primary: &ConstructKey) -> Vec<ConstructKey> {
    if primary.is_path() && !scene.files.contains_key(primary.as_str()) {
        let mut files: Vec<ConstructKey> = scene
            .files
            .keys()
            .filter(|file| primary.as_str() == ConstructKey::ROOT || file.strip_prefix(primary.as_str()).is_some_and(|rest| rest.starts_with('/')))
            .map(|file| ConstructKey::new(file.as_str()))
            .collect();
        files.sort();
        return files;
    }
    let Some(construct) = scene.construct(primary) else { return Vec::new() };
    let mut out = Vec::new();
    collect_members(scene, construct, &mut out);
    out
}

fn collect_members(scene: &Scene, parent: &Construct, out: &mut Vec<ConstructKey>) {
    for key in &parent.children {
        let Some(child) = scene.construct(key) else { continue };
        if matches!(child.kind, ConstructKind::Header | ConstructKind::Footer | ConstructKind::InnerAttribute) {
            continue;
        }
        // A group made only to hold items has no card of its own.
        if key.as_str().rsplit("::").next().is_some_and(|last| last.starts_with('{')) {
            collect_members(scene, child, out);
        } else {
            out.push(key.clone());
        }
    }
}

/// The members of `primary` that take part in a relation of `direction`,
/// narrowed to the ones that touch `other` when it is given.
pub fn touched(scene: &Scene, primary: &ConstructKey, direction: Direction, other: Option<&ConstructKey>) -> HashSet<ConstructKey> {
    let members = members(scene, primary);
    let mut out = HashSet::new();
    for (_, inner, outer) in scene.links(primary, direction) {
        if other.is_some_and(|other| !scene.relations.is_within(outer, other)) {
            continue;
        }
        if let Some(member) = members.iter().find(|member| scene.relations.is_within(inner, member)) {
            out.insert(member.clone());
        }
    }
    out
}

/// The members of the traced construct the tray lists, and why not all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberView {
    pub shown: Vec<ConstructKey>,
    /// Members the traced construct has.
    pub total: usize,
    /// The caller or dependency the members are narrowed to.
    pub narrowed_to: Option<ConstructKey>,
}

pub fn visible_members(scene: &Scene, frame: &Frame, options: &Options) -> MemberView {
    let primary = frame.primary_key();
    let all = members(scene, primary);
    let total = all.len();
    let narrowed = frame.focus.as_ref();
    let touched = touched(scene, primary, frame.direction, narrowed);
    let mut shown: Vec<ConstructKey> = match (narrowed, options.members) {
        (Some(_), _) | (None, Members::Connected) => all.into_iter().filter(|member| touched.contains(member)).collect(),
        (None, Members::All) => all,
    };
    // A widened frame keeps the construct it was widened from in view.
    if let Some(scope) = &frame.scope
        && let Some(member) = members(scene, primary).into_iter().find(|member| scene.relations.is_within(scope, member))
        && !shown.contains(&member)
    {
        shown.push(member);
    }
    if options.order == Order::Access {
        // Stable: the source order stays inside each access.
        shown.sort_by_key(|key| std::cmp::Reverse(access_rank(scene.construct(key).map(|c| c.access))));
    } else {
        let order: HashMap<ConstructKey, usize> = members(scene, primary).into_iter().enumerate().map(|(at, key)| (key, at)).collect();
        shown.sort_by_key(|key| order.get(key).copied().unwrap_or(usize::MAX));
    }
    MemberView { shown, total, narrowed_to: narrowed.cloned() }
}

fn access_rank(access: Option<Access>) -> u8 {
    match access {
        Some(Access::Public) => 3,
        Some(Access::CratePublic) => 2,
        Some(Access::Private) => 1,
        _ => 0,
    }
}

/// A place in the code that makes a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSite {
    /// The file node it is in.
    pub node: u64,
    /// 0-based.
    pub line: usize,
    pub bytes: Range<usize>,
    /// The construct that uses.
    pub from: ConstructKey,
    /// The construct that is used.
    pub to: ConstructKey,
}

/// The places where `other` and `primary` meet, with `other` a caller or a
/// dependency of it. By file, then line, so the counter always goes the same
/// way.
pub fn call_sites(scene: &Scene, primary: &ConstructKey, other: &ConstructKey, direction: Direction) -> Vec<CallSite> {
    let mut out: Vec<CallSite> = Vec::new();
    for (relation, _, outer) in scene.links(primary, direction) {
        if !scene.relations.is_within(outer, other) {
            continue;
        }
        for occurrence in &relation.occurrences {
            if out.iter().any(|known| known.node == occurrence.node && known.bytes == occurrence.bytes) {
                continue;
            }
            out.push(CallSite {
                node: occurrence.node,
                line: occurrence.line,
                bytes: occurrence.bytes.clone(),
                from: relation.source.clone(),
                to: relation.target.clone(),
            });
        }
    }
    out.sort_by(|a, b| (a.from.file_part(), a.line, a.bytes.start).cmp(&(b.from.file_part(), b.line, b.bytes.start)));
    out
}

/// How many callers and dependencies `primary` has, for the buttons that open
/// the columns. Counts constructs, not places.
pub fn counts(scene: &Scene, primary: &ConstructKey) -> (usize, usize) {
    let count = |direction| totals(&connected(scene, primary, direction)).1;
    (count(Direction::Callers), count(Direction::Dependencies))
}

/// Where the frame can be widened to: the construct that holds the traced one.
pub fn widen_target(scene: &Scene, key: &ConstructKey) -> Result<ConstructKey, &'static str> {
    if key.as_str() == ConstructKey::ROOT {
        return Err("The project root has nothing above it");
    }
    scene.relations.parent_of(key).ok_or("Nothing holds this construct in the open files")
}

pub mod actions;

#[cfg(test)]
mod tests;
