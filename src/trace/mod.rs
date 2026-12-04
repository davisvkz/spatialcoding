//! The trace tray's model: what a construct is used by (its callers), what it
//! uses (its dependencies), the trail of constructs followed so far and the
//! places in the code that make each link.
//!
//! Everything here reads a [`Scene`]: the [`RelationIndex`] and the constructs
//! of the open files, and of the closed files that [`reach`] has read. Nothing
//! here draws and nothing asks a language server.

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
        // As the reference opens: public members first, and the callers or
        // dependencies as folded cards.
        Self { members: Members::Connected, order: Order::Access, traced: Fold::Open, connected: Fold::Folded, signatures: Signatures::Auto }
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
    /// With a relative focus: whether the members are shown as if there were
    /// none (the Filter of the notice turned off). Picking a row narrows them
    /// again.
    pub unfiltered: bool,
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
    /// Whether that height was chosen (the handle, the arrows, the fit to
    /// the content). Until it is, the tray takes at most a third of the canvas.
    pub sized: bool,
    /// A height asked for (the arrows on the bar, the fit to the content),
    /// taken by the next frame.
    pub resize_to: Option<f32>,
    /// The width of the traced column and of the callers' or dependencies'.
    pub column_width: f32,
    /// Whether the plain keys (h, j, k, l, Enter, `.`, `,`) are the tray's.
    /// Space gives them to the canvas and Shift+Space takes them back.
    pub keys: bool,
}

pub const DEFAULT_HEIGHT: f32 = 300.0;
pub const DEFAULT_COLUMN_WIDTH: f32 = 340.0;
/// The narrowest and the widest a column is dragged to.
pub const COLUMN_WIDTHS: std::ops::RangeInclusive<f32> = 240.0..=720.0;
/// The most steps a trail keeps: following one more drops the first.
pub const MAX_TRAIL: usize = 64;
/// The most points the history keeps: one more drops the oldest.
pub const MAX_HISTORY: usize = 200;

impl TraceState {
    pub fn new(key: ConstructKey, direction: Direction) -> Self {
        Self {
            history: vec![Frame { trail: vec![Step { key, via: None }], primary: 0, direction, focus: None, unfiltered: false, scope: None, call_site: 0 }],
            cursor: 0,
            options: Options::default(),
            tray: TrayMode::Docked,
            height: DEFAULT_HEIGHT,
            sized: false,
            resize_to: None,
            column_width: DEFAULT_COLUMN_WIDTH,
            keys: true,
        }
    }

    /// A tray on a trail already walked: each step is used by the one before
    /// it, and the last is the one being read. `None` for an empty trail.
    pub fn with_trail(steps: Vec<ConstructKey>) -> Option<Self> {
        let mut state = Self::new(steps.first()?.clone(), Direction::Dependencies);
        state.explore_trail(steps);
        Some(state)
    }

    /// Starts a new trail that is `steps`, read at its last one. Steps past
    /// [`MAX_TRAIL`] are left out from the start.
    pub fn explore_trail(&mut self, steps: Vec<ConstructKey>) {
        let from = steps.len().saturating_sub(MAX_TRAIL);
        let trail: Vec<Step> =
            steps.into_iter().skip(from).enumerate().map(|(at, key)| Step { key, via: (at > 0).then_some(Direction::Dependencies) }).collect();
        if trail.is_empty() {
            return;
        }
        let primary = trail.len() - 1;
        self.commit(Frame { trail, primary, direction: Direction::Dependencies, focus: None, unfiltered: false, scope: None, call_site: 0 });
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
        if self.history.len() > MAX_HISTORY {
            let extra = self.history.len() - MAX_HISTORY;
            self.history.drain(..extra);
        }
        self.cursor = self.history.len() - 1;
    }

    /// Starts a new trail at `key`.
    pub fn explore(&mut self, key: ConstructKey, direction: Direction) {
        self.commit(Frame { trail: vec![Step { key, via: None }], primary: 0, direction, focus: None, unfiltered: false, scope: None, call_site: 0 });
    }

    pub fn set_direction(&mut self, direction: Direction) {
        let mut frame = self.frame().clone();
        frame.direction = direction;
        frame.focus = None;
        frame.unfiltered = false;
        frame.call_site = 0;
        self.commit(frame);
    }

    /// Picks (or lets go of) the caller or dependency the tray is read
    /// through. Not a step of the history: it changes what is shown of this one.
    pub fn select(&mut self, key: Option<ConstructKey>) {
        let frame = self.frame_mut();
        if frame.focus != key {
            frame.focus = key;
            frame.unfiltered = false;
            frame.call_site = 0;
        }
    }

    /// Narrows the members to the ones the picked row touches (`on`), or
    /// shows them as with no row picked. The row stays picked either way.
    /// False when no row is picked.
    pub fn set_filter(&mut self, on: bool) -> bool {
        let frame = self.frame_mut();
        if frame.focus.is_none() {
            return false;
        }
        frame.unfiltered = !on;
        true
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
        if frame.trail.len() > MAX_TRAIL {
            // The trail forgets where it started: its first step has nothing
            // before it.
            frame.trail.remove(0);
            frame.trail[0].via = None;
        }
        frame.primary = frame.trail.len() - 1;
        frame.focus = None;
        frame.unfiltered = false;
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
        frame.unfiltered = false;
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
        frame.unfiltered = false;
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

/// What the tray can see: the relations and the constructs of the open files
/// and, once they have been read, of the closed files that take part in a
/// relation (see [`reach`]).
pub struct Scene<'a> {
    relations: &'a RelationIndex,
    /// The relations with an end in a closed file.
    beyond: Option<&'a reach::Reading>,
    /// By the key of the file.
    files: Arc<SceneFiles>,
    open: usize,
    /// The text of the open files, by node, when the scene was given it.
    texts: HashMap<u64, &'a str>,
    /// The open files themselves, to read their text from.
    nodes: Option<&'a crate::nodes::node_store::NodeStore>,
}

/// The files a scene reads, by the key of the file: the node of an open one
/// (or the id a closed one goes by) and its constructs.
pub type SceneFiles = HashMap<ConstructKey, (u64, Arc<FileConstructs>)>;

impl<'a> Scene<'a> {
    pub fn new(relations: &'a RelationIndex, files: impl IntoIterator<Item = (u64, Arc<FileConstructs>)>) -> Self {
        let files: SceneFiles = files.into_iter().map(|(node, constructs)| (constructs.file().key.clone(), (node, constructs))).collect();
        Self { relations, beyond: None, open: files.len(), files: Arc::new(files), texts: HashMap::new(), nodes: None }
    }

    /// A scene of files already gathered ([`files`](Self::files_read) of
    /// another scene of the same relations and reading), `open` of them open.
    pub fn of(relations: &'a RelationIndex, beyond: Option<&'a reach::Reading>, files: Arc<SceneFiles>, open: usize) -> Self {
        Self { relations, beyond, open, files, texts: HashMap::new(), nodes: None }
    }

    /// The files this scene reads, to make another scene of.
    pub fn files_read(&self) -> Arc<SceneFiles> {
        self.files.clone()
    }

    /// Reads the text of the open files from their nodes.
    pub fn with_nodes(mut self, nodes: &'a crate::nodes::node_store::NodeStore) -> Self {
        self.nodes = Some(nodes);
        self
    }

    /// Also reads the closed files of `reading`. A file that has been opened
    /// since it was read is the open one.
    pub fn with_reading(mut self, reading: Option<&'a reach::Reading>) -> Self {
        let Some(reading) = reading else { return self };
        let files = Arc::make_mut(&mut self.files);
        for (id, file) in &reading.closed {
            files.entry(file.constructs.file().key.clone()).or_insert_with(|| (*id, file.constructs.clone()));
        }
        self.beyond = Some(reading);
        self
    }

    /// Also knows the text of the open files, so that the names of one path
    /// (`Enum::Variant`) are read as one place.
    pub fn with_texts(mut self, texts: impl IntoIterator<Item = (u64, &'a str)>) -> Self {
        self.texts = texts.into_iter().collect();
        self
    }

    /// The text of the file that goes by `node`, open or closed.
    fn text_of(&self, node: u64) -> Option<&'a str> {
        self.texts
            .get(&node)
            .copied()
            .or_else(|| self.nodes.and_then(|nodes| nodes.get_file(node)).map(|file| file.content.as_str()))
            .or_else(|| self.closed_file(node).map(|file| &*file.text))
    }

    /// How many open files the tray reads from.
    pub fn file_count(&self) -> usize {
        self.open
    }

    /// How many closed files were read for their relations.
    pub fn closed_count(&self) -> usize {
        self.beyond.map_or(0, |reading| reading.files_read)
    }

    /// What was left out of the closed files, when something was.
    pub fn left_out(&self) -> Option<String> {
        let reading = self.beyond?;
        let files = |count: usize| if count == 1 { "1 file".to_owned() } else { format!("{count} files") };
        let (asked, read) = (
            (reading.unasked > 0).then(|| format!("{} not asked about", files(reading.unasked))),
            (reading.unread > 0).then(|| format!("{} not read", files(reading.unread))),
        );
        let parts: Vec<String> = [asked, read].into_iter().flatten().collect();
        (!parts.is_empty()).then(|| format!("Closed files: {}. The list may be partial", parts.join(", ")))
    }

    pub fn construct(&self, key: &ConstructKey) -> Option<&Construct> {
        self.files.get(key.file_part())?.1.get(key)
    }

    /// The file a construct is in: the node of an open file, or the id a
    /// closed one goes by ([`reach::closed_id`]).
    pub fn node_of(&self, key: &ConstructKey) -> Option<u64> {
        self.files.get(key.file_part()).map(|(node, _)| *node)
    }

    /// The file node a construct is in, when its file is on the canvas.
    pub fn open_node_of(&self, key: &ConstructKey) -> Option<u64> {
        self.node_of(key).filter(|node| !reach::is_closed_id(*node))
    }

    /// Whether `key` is in a file that was read and is not on the canvas.
    pub fn is_closed(&self, key: &ConstructKey) -> bool {
        self.node_of(key).is_some_and(reach::is_closed_id)
    }

    /// The closed file that goes by `id`.
    pub fn closed_file(&self, id: u64) -> Option<&'a reach::ClosedFile> {
        self.beyond?.closed.get(&id)
    }

    pub fn file(&self, key: &ConstructKey) -> Option<&Arc<FileConstructs>> {
        self.files.get(key.file_part()).map(|(_, constructs)| constructs)
    }

    /// Whether the tray can read `key`: a construct or a file that was read,
    /// or a directory holding such files.
    pub fn knows(&self, key: &ConstructKey) -> bool {
        if key.is_path() { self.is_directory(key) || self.files.contains_key(key.as_str()) } else { self.construct(key).is_some() }
    }

    fn is_directory(&self, key: &ConstructKey) -> bool {
        let prefix = key.as_str();
        prefix == ConstructKey::ROOT || self.files.keys().any(|file| file.as_str().strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')))
    }

    /// The name a construct is known by.
    pub fn name(&self, key: &ConstructKey) -> String {
        match self.construct(key) {
            Some(construct) if matches!(construct.kind, ConstructKind::File) => key.as_str().rsplit('/').next().unwrap_or(key.as_str()).to_owned(),
            Some(construct) => construct.name.clone(),
            None => key.as_str().rsplit('/').next().unwrap_or(key.as_str()).to_owned(),
        }
    }

    /// The index that has read the file of `key`.
    fn index_of(&self, key: &ConstructKey) -> &RelationIndex {
        match self.beyond {
            Some(reading) if !self.relations.knows(key) && reading.relations.knows(key) => &reading.relations,
            _ => self.relations,
        }
    }

    /// The construct that holds `key`.
    pub fn parent_of(&self, key: &ConstructKey) -> Option<ConstructKey> {
        self.index_of(key).parent_of(key)
    }

    /// The step up from the key `key` is the text of, read from the index
    /// that has read its file.
    fn parent_text(&self, key: &'a str) -> Option<&'a str> {
        let index: &'a RelationIndex = match self.beyond {
            Some(reading) if !self.relations.knows_text(key) && reading.relations.knows_text(key) => &reading.relations,
            _ => self.relations,
        };
        index.parent_text(key)
    }

    /// Whether `key` is `container` or inside it.
    pub fn is_within(&self, key: &ConstructKey, container: &ConstructKey) -> bool {
        let mut at = Some(key.as_str());
        while let Some(current) = at {
            if current == container.as_str() {
                return true;
            }
            at = self.parent_text(current);
        }
        false
    }

    /// The declaration that stands for `key` as a card.
    fn card_of(&self, key: &ConstructKey) -> ConstructKey {
        self.index_of(key).lift(key, Level::Module)
    }

    fn is_open_file(&self, key: &ConstructKey) -> bool {
        self.files.get(key.file_part()).is_some_and(|(node, _)| !reach::is_closed_id(*node))
    }

    /// The relations of `primary` in `direction`, with the end that is inside
    /// `primary` and the one outside.
    fn links(&self, primary: &ConstructKey, direction: Direction) -> Vec<(&Relation, &ConstructKey, &ConstructKey)> {
        profiling::function_scope!();
        let of = |index: &'a RelationIndex| -> Vec<(&'a Relation, &'a ConstructKey, &'a ConstructKey)> {
            match direction {
                Direction::Callers => index.inbound(primary).into_iter().map(|r| (r, &r.target, &r.source)).collect(),
                Direction::Dependencies => index.outbound(primary).into_iter().map(|r| (r, &r.source, &r.target)).collect(),
            }
        };
        let mut out = of(self.relations);
        if let Some(reading) = self.beyond {
            // A file opened since the reading has its relations in the edges.
            out.extend(of(&reading.relations).into_iter().filter(|(relation, _, _)| !(self.is_open_file(&relation.source) && self.is_open_file(&relation.target))));
        }
        out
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
    profiling::function_scope!();
    let mut items: BTreeMap<ConstructKey, (usize, usize)> = BTreeMap::new();
    for (relation, _, outer) in scene.links(primary, direction) {
        let key = scene.card_of(outer);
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

/// The parts of `primary`: every construct inside a file or a type, however
/// deep (a type and its fields, an enum and its variants, the methods of an
/// `impl`), in source order; a directory's files. An inherent `impl` block
/// is not a member itself: its methods are. Empty for a construct with
/// nothing in it. This is the count of the reference: its "4 of 46 members"
/// of ripgrep's `parse.rs` are these 46.
pub fn members(scene: &Scene, primary: &ConstructKey) -> Vec<ConstructKey> {
    profiling::function_scope!();
    if primary.is_path() && !scene.files.contains_key(primary.as_str()) {
        let mut files: Vec<ConstructKey> = scene
            .files
            .keys()
            .filter(|file| primary.as_str() == ConstructKey::ROOT || file.as_str().strip_prefix(primary.as_str()).is_some_and(|rest| rest.starts_with('/')))
            .cloned()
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
        // A group made only to hold items has no card of its own, and
        // neither has an inherent `impl`: what they hold has.
        let holder = key.as_str().rsplit("::").next().is_some_and(|last| last.starts_with('{')) || child.kind == ConstructKind::Impl;
        if !holder {
            out.push(key.clone());
        }
        collect_members(scene, child, out);
    }
}

/// The members of `primary` that take part in a relation of `direction`,
/// narrowed to the ones that touch `other` when it is given.
pub fn touched(scene: &Scene, primary: &ConstructKey, direction: Direction, other: Option<&ConstructKey>) -> HashSet<ConstructKey> {
    profiling::function_scope!();
    touched_of(scene, &members(scene, primary), primary, direction, other)
}

fn touched_of(scene: &Scene, members: &[ConstructKey], primary: &ConstructKey, direction: Direction, other: Option<&ConstructKey>) -> HashSet<ConstructKey> {
    let known: HashSet<&str> = members.iter().map(ConstructKey::as_str).collect();
    let mut out: HashSet<ConstructKey> = HashSet::new();
    for (_, inner, outer) in scene.links(primary, direction) {
        if other.is_some_and(|other| !scene.is_within(outer, other)) {
            continue;
        }
        // The innermost one: a use of a variant touches the variant, not
        // its enum. Climbing from the end, the first member met is the
        // deepest that holds it.
        let mut at = Some(inner.as_str());
        while let Some(current) = at {
            if let Some(member) = known.get(current) {
                if !out.contains(*member) {
                    out.insert(ConstructKey::new(*member));
                }
                break;
            }
            at = scene.parent_text(current);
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
    /// The caller or dependency the members are narrowed to: the relative
    /// focus, unless its filter is off.
    pub narrowed_to: Option<ConstructKey>,
}

pub fn visible_members(scene: &Scene, frame: &Frame, options: &Options) -> MemberView {
    profiling::function_scope!();
    let primary = frame.primary_key();
    let all = members(scene, primary);
    let total = all.len();
    let narrowed = frame.focus.as_ref().filter(|_| !frame.unfiltered);
    let order: HashMap<ConstructKey, usize> = all.iter().cloned().enumerate().map(|(at, key)| (key, at)).collect();
    let within_scope = frame.scope.as_ref().and_then(|scope| all.iter().find(|member| scene.is_within(scope, member)).cloned());
    let touched = touched_of(scene, &all, primary, frame.direction, narrowed);
    // A picked row with its filter off lists every member, whatever Members
    // says: that is what the filter is switched off for.
    let unfiltered = frame.focus.is_some() && frame.unfiltered;
    let mut shown: Vec<ConstructKey> = match (narrowed, options.members) {
        _ if unfiltered => all,
        (Some(_), _) | (None, Members::Connected) => all.into_iter().filter(|member| touched.contains(member)).collect(),
        (None, Members::All) => all,
    };
    // A widened frame keeps the construct it was widened from in view.
    if let Some(member) = within_scope
        && !shown.contains(&member)
    {
        shown.push(member);
    }
    if options.order == Order::Access {
        // Stable: the source order stays inside each access.
        shown.sort_by_key(|key| std::cmp::Reverse(access_rank(scene.construct(key).map(|c| c.access))));
    } else {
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
    profiling::function_scope!();
    let mut out: Vec<CallSite> = Vec::new();
    let mut seen: HashSet<(u64, usize, usize)> = HashSet::new();
    for (relation, _, outer) in scene.links(primary, direction) {
        if !scene.is_within(outer, other) {
            continue;
        }
        for occurrence in &relation.occurrences {
            if !seen.insert((occurrence.node, occurrence.bytes.start, occurrence.bytes.end)) {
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
    // The names of one path (`ParseResult::Err`, `parse.alpha`) are one
    // place: the place of the last name, which is the most exact, over the
    // whole path.
    let mut merged: Vec<CallSite> = Vec::with_capacity(out.len());
    for site in out {
        let joined = merged.last().is_some_and(|before| {
            before.node == site.node
                && before.line == site.line
                && before.bytes.end <= site.bytes.start
                && scene.text_of(site.node).and_then(|text| text.get(before.bytes.end..site.bytes.start)).is_some_and(|between| matches!(between, "::" | "."))
        });
        match merged.last_mut() {
            Some(before) if joined => {
                before.bytes.end = site.bytes.end;
                before.to = site.to;
            }
            _ => merged.push(site),
        }
    }
    // An import is a place only when the caller has no other: the statement
    // that brings a name in is not a use of it.
    let is_import = |site: &CallSite| scene.construct(&site.from).is_some_and(|construct| construct.kind == ConstructKind::Import);
    if merged.iter().any(|site| !is_import(site)) {
        merged.retain(|site| !is_import(site));
    }
    merged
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
    scene.parent_of(key).ok_or("Nothing holds this construct in the files that were read")
}

pub mod actions;
pub mod reach;
pub mod view;

#[cfg(test)]
mod tests;
