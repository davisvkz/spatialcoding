//! What the trace tray reads past the open files.
//!
//! The canvas only knows the files that are open on it, and so do its edges.
//! A reader following a construct wants its callers wherever they are, so
//! with the tray open the rest of the folder is read here, away from the
//! frame:
//!
//! - the syntax of every file of the folder gives the imports between them;
//! - what the language servers already said of the open files gives the uses
//!   of their symbols in closed ones (the dependency indexer keeps those
//!   answers and only leaves them out of the edges);
//! - the closed files a reader is most likely to step into (the ones on the
//!   trail, and the ones the traced file and the other open files import) are
//!   handed to the indexer, so that what they define has its uses known too.
//!
//! Which closed files a construct uses is not always in the syntax (a name of
//! another crate, a method of a type): for the construct being traced the
//! language server is asked where each name in it is defined
//! ([`names_in`]), and the closed files it answers with are handed to the
//! indexer first.
//!
//! The result is a second [`RelationIndex`], of the relations that have an end
//! in a closed file. The canvas never reads it: its wires come from the edges
//! of the open files, as before.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use rayon::prelude::*;

use crate::analysis::dependencies::indexer::{SymbolUses, links_beyond};
use crate::analysis::dependencies::{DependencyLink, LineSpan, OpenFiles, local};
use crate::analysis::lsp::manager::{LspRequest, LspResponse, RequestId, ServerStatus};
use crate::analysis::lsp::{Position, server_for};
use crate::analysis::relations::RelationIndex;
use crate::edges::edge_store::{Edge, EdgeStore};
use crate::edges::style::RelationshipType;
use crate::model::FileConstructs;
use crate::state::AppState;

/// The most closed files handed to the language servers at a time.
pub const MAX_READ: usize = 64;
/// The most files of a folder whose syntax is read.
pub const MAX_FOLDER_FILES: usize = 4000;
/// The most names of a construct the language server is asked about.
pub const MAX_NAMES: usize = 80;
/// A closed file longer than this is not read.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

const CLOSED_BIT: u64 = 1 << 63;
/// Set in the id of an edge that is not in the store.
const DETACHED_BIT: u64 = 1 << 62;

/// The id a closed file goes by where an open one has its node's.
pub fn closed_id(path: &Path) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    hasher.finish() | CLOSED_BIT
}

pub fn is_closed_id(id: u64) -> bool {
    id & CLOSED_BIT != 0
}

/// A file read from disk that is not on the canvas.
#[derive(Debug, Clone)]
pub struct ClosedFile {
    pub path: PathBuf,
    pub text: Arc<str>,
    pub constructs: Arc<FileConstructs>,
}

/// What a reading was made of: it is up to date while this is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    /// The open files and their text.
    open: u64,
    /// A hash of the list of the folder's files, and how long it is.
    folder: (u64, usize),
    /// Grows when a file of the folder changes on disk.
    disk: u64,
    /// The answers the dependency indexer had taken in.
    answers: u64,
    /// The files of the trail.
    trail: u64,
    /// How many constructs the language server was asked about.
    discovered: u64,
}

pub struct OpenFile {
    pub id: u64,
    pub path: PathBuf,
    pub text: Arc<str>,
    pub constructs: Option<Arc<FileConstructs>>,
}

/// A picture of what the reading needs, taken on the frame's thread.
pub struct Input {
    pub stamp: Stamp,
    pub root: PathBuf,
    pub folder: Vec<PathBuf>,
    pub open: Vec<OpenFile>,
    pub uses: Vec<SymbolUses>,
    /// The files of the trail, the one being traced first.
    pub trail: Vec<PathBuf>,
    /// The files that define what the constructs of the trail use, as the
    /// language server said, the traced one's first.
    pub discovered: Vec<PathBuf>,
    /// What changed on disk since the reading before this one.
    pub disk: DiskChange,
}

/// What the watcher saw change on disk between two readings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskChange {
    /// The files whose text may be another: only these are read again.
    pub paths: Vec<PathBuf>,
    /// A file appeared or vanished, or the rules of what is listed changed:
    /// what an import resolves to may be another file.
    pub listing: bool,
    /// Nothing says which files changed: every one is read again.
    pub everything: bool,
}

/// Which closed files were read: the list of the folder and the disk's count.
type ClosedKey = ((u64, usize), u64);

/// What one reading leaves for the next: the text of the closed files, the
/// links their syntax gave and the constructs already read.
#[derive(Default)]
pub struct Kept {
    closed_key: Option<ClosedKey>,
    texts: HashMap<PathBuf, Arc<str>>,
    /// The files with no text to read, and whether for being too long.
    unreadable: HashMap<PathBuf, bool>,
    /// The list of the folder the texts were read of.
    folder_key: Option<(u64, usize)>,
    /// The closed files and the hash of the open ones the links were read of.
    syntax_key: Option<(ClosedKey, u64)>,
    /// The syntax links with an end in a closed file.
    links: Vec<DependencyLink>,
    constructs: HashMap<PathBuf, Arc<FileConstructs>>,
    open_constructs: HashMap<PathBuf, (Arc<str>, Arc<FileConstructs>)>,
    parse: local::ParseCache,
}

/// The relations with an end in a closed file, and those files.
#[derive(Debug, Default)]
pub struct Reading {
    pub stamp: Stamp,
    pub relations: RelationIndex,
    /// By [`closed_id`].
    pub closed: HashMap<u64, ClosedFile>,
    /// Closed files whose syntax was read.
    pub files_read: usize,
    /// The closed files to hand to the language servers.
    pub wanted: Vec<(PathBuf, Arc<str>)>,
    /// Closed files a language server could have been asked about and was
    /// not, for there being more than [`MAX_READ`].
    pub unasked: usize,
    /// Text files of the folder left unread: too many of them, or too long.
    pub unread: usize,
}

/// Why a file of the folder has no text here.
enum Unread {
    /// Longer than [`MAX_FILE_BYTES`]: something may be missing for it.
    TooLong,
    /// Not text (an image, a binary) or gone: nothing to read in it.
    NotText,
}

fn read_text(path: &Path) -> Result<Arc<str>, Unread> {
    if std::fs::metadata(path).map_err(|_| Unread::NotText)?.len() > MAX_FILE_BYTES {
        return Err(Unread::TooLong);
    }
    crate::fs::loader::read_file_content(path).map(Arc::from).map_err(|_| Unread::NotText)
}

/// Reads past the open files of `input`. Runs away from the frame.
#[tracing::instrument(level = "debug", name = "trace reach", skip_all, fields(open = input.open.len()))]
pub fn read(input: Input, mut kept: Kept) -> (Reading, Kept) {
    profiling::function_scope!();
    let open_ids: HashMap<&Path, u64> = input.open.iter().map(|file| (file.path.as_path(), file.id)).collect();
    let is_open = |path: &Path| open_ids.contains_key(path);
    let closed_key = (input.stamp.folder, input.stamp.disk);
    if kept.closed_key != Some(closed_key) {
        // What the watcher named is read again, and nothing else: the text
        // and the constructs of the other closed files are the ones kept.
        let relisted = kept.folder_key.is_some_and(|folder| folder != input.stamp.folder);
        if input.disk.everything {
            kept.texts.clear();
            kept.unreadable.clear();
            kept.constructs.clear();
        }
        for path in &input.disk.paths {
            kept.texts.remove(path);
            kept.unreadable.remove(path);
            kept.constructs.remove(path);
        }
        if input.disk.everything || input.disk.listing || relisted {
            kept.parse.forget_analyses();
        }
        kept.syntax_key = None;
        kept.closed_key = Some(closed_key);
        kept.folder_key = Some(input.stamp.folder);
    }
    let folder: Vec<&PathBuf> = input.folder.iter().take(MAX_FOLDER_FILES).collect();
    let missing: Vec<&PathBuf> =
        folder.iter().copied().filter(|path| !is_open(path) && !kept.texts.contains_key(*path) && !kept.unreadable.contains_key(*path)).collect();
    let texts: Vec<(&PathBuf, Result<Arc<str>, Unread>)> = missing.par_iter().map(|path| (*path, read_text(path))).collect();
    for (path, text) in texts {
        match text {
            Ok(text) => drop(kept.texts.insert(path.clone(), text)),
            Err(why) => drop(kept.unreadable.insert(path.clone(), matches!(why, Unread::TooLong))),
        }
    }
    let mut files: Vec<(&Path, &str)> = input.open.iter().map(|file| (file.path.as_path(), &*file.text)).collect();
    files.extend(folder.iter().filter(|path| !is_open(path)).filter_map(|path| kept.texts.get(*path).map(|text| (path.as_path(), &**text))));
    let files_read = files.len() - input.open.len();
    let all = OpenFiles::new(files.iter().copied());

    let syntax_key = (closed_key, input.stamp.open);
    if kept.syntax_key != Some(syntax_key) {
        let analysis = local::analyze(&input.root, &all, &mut kept.parse);
        kept.links = analysis.links.into_iter().filter(|link| !(is_open(&link.source) && is_open(&link.target))).collect();
        kept.syntax_key = Some(syntax_key);
    }
    let imports: HashSet<(PathBuf, PathBuf, LineSpan)> = kept
        .links
        .iter()
        .filter(|link| link.relationship == RelationshipType::Imports)
        .map(|link| (link.source.clone(), link.target.clone(), link.usage))
        .collect();
    let said = links_beyond(&input.uses, &all, &is_open, &imports);

    let id_of = |path: &Path| open_ids.get(path).copied().unwrap_or_else(|| closed_id(path));
    let mut scratch = EdgeStore::default();
    let mut mentioned: HashSet<&Path> = HashSet::new();
    for link in kept.links.iter().chain(&said) {
        scratch.add_link(id_of(&link.source), id_of(&link.target), link);
        mentioned.extend([link.source.as_path(), link.target.as_path()]);
    }
    mentioned.extend(input.trail.iter().map(PathBuf::as_path));
    // A closed file's uses of its own constructs count too (decision-207).
    let edges: Vec<Edge> = scratch
        .relation_edges()
        .cloned()
        .map(|mut edge| {
            edge.id |= DETACHED_BIT;
            edge
        })
        .collect();

    // The constructs of every file a relation or the trail mentions.
    let relative = |path: &Path| path.strip_prefix(&input.root).unwrap_or(path).to_path_buf();
    let unread_closed: Vec<(&Path, &Arc<str>)> = mentioned
        .iter()
        .filter(|path| !is_open(path) && !kept.constructs.contains_key(**path))
        .filter_map(|path| kept.texts.get(*path).map(|text| (*path, text)))
        .collect();
    let built: Vec<(PathBuf, Arc<FileConstructs>)> =
        unread_closed.par_iter().map(|(path, text)| (path.to_path_buf(), Arc::new(FileConstructs::new(&relative(path), text)))).collect();
    kept.constructs.extend(built);
    let mut constructs: HashMap<u64, Arc<FileConstructs>> = HashMap::new();
    let mut closed: HashMap<u64, ClosedFile> = HashMap::new();
    for path in &mentioned {
        if is_open(path) {
            continue;
        }
        let (Some(text), Some(read)) = (kept.texts.get(*path), kept.constructs.get(*path)) else { continue };
        let id = closed_id(path);
        constructs.insert(id, read.clone());
        closed.insert(id, ClosedFile { path: path.to_path_buf(), text: text.clone(), constructs: read.clone() });
    }
    for file in &input.open {
        if !mentioned.contains(file.path.as_path()) {
            continue;
        }
        let read = match (&file.constructs, kept.open_constructs.get(&file.path)) {
            (Some(read), _) => read.clone(),
            (None, Some((text, read))) if **text == *file.text => read.clone(),
            _ => {
                let read = Arc::new(FileConstructs::new(&relative(&file.path), &file.text));
                kept.open_constructs.insert(file.path.clone(), (file.text.clone(), read.clone()));
                read
            }
        };
        constructs.insert(file.id, read);
    }
    let relations = RelationIndex::build(edges.iter(), &|id| constructs.get(&id).cloned());

    // Who the language servers should be asked about next: the closed files
    // of the trail, then what the traced file imports, then what the rest of
    // the trail and the other open files import.
    let mut candidates: Vec<&Path> = input.trail.iter().chain(&input.discovered).map(PathBuf::as_path).filter(|path| !is_open(path)).collect();
    let mut sources: Vec<&Path> = input.trail.iter().map(PathBuf::as_path).collect();
    let mut rest: Vec<&Path> = input.open.iter().map(|file| file.path.as_path()).collect();
    rest.sort();
    sources.extend(rest);
    for source in sources {
        let mut targets: Vec<&Path> =
            kept.links.iter().filter(|link| link.source == source && !is_open(&link.target)).map(|link| link.target.as_path()).collect();
        targets.sort();
        candidates.extend(targets);
    }
    let mut seen = HashSet::new();
    candidates.retain(|path| server_for(path).is_some() && kept.texts.contains_key(*path) && seen.insert(*path));
    let unasked = candidates.len().saturating_sub(MAX_READ);
    let wanted = candidates.into_iter().take(MAX_READ).map(|path| (path.to_path_buf(), kept.texts[path].clone())).collect();
    let unread = input.folder.len().saturating_sub(MAX_FOLDER_FILES) + folder.iter().filter(|path| kept.unreadable.get(**path).copied().unwrap_or(false)).count();

    drop(all);
    (Reading { stamp: input.stamp, relations, closed, files_read, wanted, unasked, unread }, kept)
}

/// The reading the tray has, and the one on its way.
#[derive(Default)]
pub struct Reach {
    reading: Option<Reading>,
    job: Option<Receiver<(Reading, Kept)>>,
    kept: Option<Kept>,
    /// The list of the folder's files the stamp names, held so that its
    /// address is not given to another list.
    folder: Option<std::rc::Rc<Vec<PathBuf>>>,
    /// The hash of that list: two lists of the same files are the same.
    folder_hash: u64,
    disk: u64,
    /// What changed on disk since the last reading was started.
    changed: DiskChange,
    /// The text of the open files as the last reading was given it, by node
    /// and the hash of the text: copied again only when it is another.
    texts: HashMap<u64, (u64, Arc<str>)>,
    /// When the last reading was started.
    last_start: Option<std::time::Instant>,
    /// Whether the reading is behind what the app shows now.
    behind: bool,
    /// The files that define what a construct uses, by the construct's key.
    discovered: HashMap<String, Vec<PathBuf>>,
    /// The server was not running when it was asked: its answer is not kept.
    provisional: bool,
    /// The construct is not asked about yet: its server is not ready.
    waiting_for_server: bool,
    /// Grows whenever what the language server said changes.
    discoveries: u64,
    /// The construct the language server is being asked about, and which
    /// server.
    asking: Option<(String, RequestId, crate::analysis::lsp::ServerId)>,
    /// Reads on the frame's thread, for the tests to see the same thing on
    /// every run.
    pub inline: bool,
    /// Grows whenever the reading the tray has is another one.
    installed: u64,
    /// How many readings were started since the app began: what a test
    /// counts to see that nothing is read twice.
    pub started: u64,
}

impl Reach {
    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// A number that is the same while [`reading`](Self::reading) is.
    pub fn installed(&self) -> u64 {
        self.installed
    }

    /// True while a reading is on its way or the one there is behind.
    pub fn is_loading(&self) -> bool {
        self.job.is_some() || self.behind || self.asking.is_some() || self.waiting_for_server
    }

    /// The files the language server said the construct `key` uses, once it
    /// has answered.
    pub fn discovered(&self, key: &str) -> Option<&[PathBuf]> {
        self.discovered.get(key).map(Vec::as_slice)
    }

    /// Takes the answer to what the tray asked; another answer is handed back.
    pub fn receive(&mut self, id: RequestId, response: LspResponse) -> Option<LspResponse> {
        if self.asking.as_ref().is_none_or(|(_, asked, _)| *asked != id) {
            return Some(response);
        }
        let (key, _, server) = self.asking.take()?;
        if std::mem::take(&mut self.provisional) && !matches!(response, LspResponse::Definitions(Err(_))) {
            return None;
        }
        let files = match response {
            // A name is defined in a file of the same language: its server's.
            LspResponse::Definitions(Ok(files)) => files.into_iter().filter(|file| server_for(file).is_some_and(|(of, _)| of == server)).collect(),
            _ => Vec::new(),
        };
        self.discovered.insert(key, files);
        self.discoveries += 1;
        None
    }

    /// Files of the folder changed on disk and nothing says which: every
    /// closed file is read again.
    pub fn disk_changed(&mut self) {
        self.disk += 1;
        self.changed.everything = true;
    }

    /// The watcher saw `batch` change on disk: those files are read again.
    pub fn disk_changed_at(&mut self, batch: &crate::fs::watcher::WatchBatch) {
        self.disk += 1;
        // With nothing read there is nothing to read again.
        if self.kept.is_none() && self.job.is_none() {
            return;
        }
        self.changed.paths.extend(batch.modified.iter().chain(&batch.created).chain(&batch.removed).cloned());
        self.changed.listing |= !batch.created.is_empty() || !batch.removed.is_empty() || batch.rules_changed;
    }

    fn is_idle(&self) -> bool {
        self.reading.is_none() && self.job.is_none() && self.kept.is_none() && self.folder.is_none() && self.asking.is_none() && self.discovered.is_empty()
    }

    /// Takes in a finished reading. True when there is a new one.
    fn poll(&mut self) -> bool {
        let Some(job) = &self.job else { return false };
        match job.try_recv() {
            Ok((reading, kept)) => {
                self.reading = Some(reading);
                self.installed += 1;
                self.kept = Some(kept);
                self.job = None;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                crate::telemetry::worker_lost("trace reach");
                self.job = None;
                false
            }
        }
    }
}

/// How long the answers of a language server that is still answering are
/// waited for before the closed files are read with them.
const ANSWERS_SETTLE: std::time::Duration = std::time::Duration::from_millis(250);

/// The list of the folder's files and its hash, worked out when the list is
/// another one.
fn folder_of(state: &mut AppState) -> u64 {
    let folder = crate::workspace::folder_text_files(state);
    if state.reach.folder.as_ref().is_none_or(|held| !std::rc::Rc::ptr_eq(held, &folder)) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        folder.hash(&mut hasher);
        state.reach.folder_hash = hasher.finish();
        state.reach.folder = Some(folder);
    }
    state.reach.folder_hash
}

fn stamp_of(state: &AppState) -> Stamp {
    let open = state
        .node_store
        .file_nodes
        .values()
        .fold(0u64, |acc, node| acc ^ node.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ node.content_hash.rotate_left(17));
    let folder = crate::workspace::folder_text_files(state);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Some(trace) = &state.trace {
        let frame = trace.frame();
        frame.primary_key().file_part().hash(&mut hasher);
        for step in &frame.trail {
            step.key.file_part().hash(&mut hasher);
        }
    }
    Stamp {
        open,
        folder: (state.reach.folder_hash, folder.len()),
        disk: state.reach.disk,
        answers: state.deps.answers(),
        trail: hasher.finish(),
        discovered: state.reach.discoveries,
    }
}

fn input_of(state: &mut AppState, root: &Path, stamp: Stamp) -> Input {
    profiling::function_scope!();
    let folder = crate::workspace::folder_text_files(state);
    // The text of a file that did not change is the copy made before.
    let mut texts = std::mem::take(&mut state.reach.texts);
    texts.retain(|id, _| state.node_store.file_nodes.contains_key(id));
    let open = state
        .node_store
        .file_nodes
        .values()
        .map(|node| {
            let text = match texts.get(&node.id) {
                Some((hash, text)) if *hash == node.content_hash => text.clone(),
                _ => {
                    let text: Arc<str> = Arc::from(node.content.as_str());
                    texts.insert(node.id, (node.content_hash, text.clone()));
                    text
                }
            };
            OpenFile { id: node.id, path: node.path.clone(), text, constructs: state.constructs.read(node.id) }
        })
        .collect();
    state.reach.texts = texts;
    let disk = std::mem::take(&mut state.reach.changed);
    let mut trail: Vec<PathBuf> = Vec::new();
    if let Some(trace) = &state.trace {
        let frame = trace.frame();
        for key in std::iter::once(frame.primary_key()).chain(frame.trail.iter().map(|step| &step.key)) {
            let path = root.join(key.file_part());
            if key.as_str() != crate::model::ConstructKey::ROOT && !trail.contains(&path) {
                trail.push(path);
            }
        }
    }
    let mut discovered: Vec<PathBuf> = Vec::new();
    if let Some(trace) = &state.trace {
        let frame = trace.frame();
        for key in std::iter::once(frame.primary_key()).chain(frame.trail.iter().map(|step| &step.key)) {
            for path in state.reach.discovered.get(key.as_str()).into_iter().flatten() {
                if !discovered.contains(path) {
                    discovered.push(path.clone());
                }
            }
        }
    }
    Input { stamp, root: root.to_path_buf(), folder: folder.to_vec(), open, uses: state.deps.uses_beyond_open(), trail, discovered, disk }
}

/// Words that are never the name of something defined in a file.
const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "crate", "def", "default", "do", "dyn", "else", "enum", "export",
    "extends", "extern", "false", "fn", "for", "from", "func", "function", "if", "impl", "import", "in", "interface", "let", "loop", "match", "mod",
    "move", "mut", "new", "nil", "null", "package", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "switch", "this", "trait",
    "true", "try", "type", "undefined", "unsafe", "use", "var", "void", "where", "while", "yield", "None", "Some", "Ok", "Err",
];

/// Where each name of lines `first..=last` of `text` is first written, for
/// the language server to say where it is defined: at most [`MAX_NAMES`]
/// names, none of them a keyword or a number.
pub fn names_in(text: &str, first: usize, last: usize) -> Vec<Position> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    for (line, content) in text.lines().enumerate().skip(first).take(last + 1 - first.min(last + 1)) {
        let code = content.split("//").next().unwrap_or(content);
        let mut start = None;
        for (at, ch) in code.char_indices().chain(std::iter::once((code.len(), ' '))) {
            let word = ch.is_alphanumeric() || ch == '_';
            match (start, word) {
                (None, true) => start = Some(at),
                (Some(from), false) => {
                    start = None;
                    let name = &code[from..at];
                    if name.starts_with(|first: char| first.is_ascii_digit()) || KEYWORDS.contains(&name) || !seen.insert(name) {
                        continue;
                    }
                    out.push(Position { line, character: code[..from].encode_utf16().count() });
                    if out.len() == MAX_NAMES {
                        return out;
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Asks the language server where the names of the construct being traced
/// are defined, once for each construct.
fn discover(state: &mut AppState, root: &Path) {
    let Some(trace) = &state.trace else { return };
    let key = trace.primary().clone();
    state.reach.waiting_for_server = false;
    // A server that is starting or indexing answers with what it knows so
    // far, and one may be ready for a moment before it starts indexing: what
    // it said until now is asked again once it is ready.
    let busy = server_for(&root.join(key.file_part()))
        .is_some_and(|(server, _)| matches!(state.lsp.manager.status(server, root), Some(ServerStatus::Starting | ServerStatus::Indexing)));
    if busy {
        if !state.reach.discovered.is_empty() {
            state.reach.discovered.clear();
            state.reach.discoveries += 1;
        }
        state.reach.waiting_for_server = true;
        return;
    }
    if state.reach.asking.is_some() || state.reach.discovered.contains_key(key.as_str()) {
        return;
    }
    let asked = {
        let scene = super::actions::scene_of(state);
        let source = scene.construct(&key).zip(scene.node_of(&key)).and_then(|(construct, node)| {
            let (path, text) = match scene.closed_file(node) {
                Some(file) => (file.path.clone(), file.text.to_string()),
                None => state.node_store.get_file(node).map(|file| (file.path.clone(), file.content.clone()))?,
            };
            Some((path, names_in(&text, construct.lines.start, construct.lines.end), text))
        });
        source.and_then(|(path, positions, text)| {
            let (server, language_id) = server_for(&path)?;
            (!positions.is_empty()).then_some((server, LspRequest::Definitions { path, language_id, text, positions }))
        })
    };
    match asked {
        // A server that is not running yet is started by the question, and
        // asked again when it is ready.
        Some((server, _)) if matches!(state.lsp.manager.status(server, root), Some(ServerStatus::Failed(_))) => {
            state.reach.discovered.insert(key.as_str().to_owned(), Vec::new());
            state.reach.discoveries += 1;
        }
        Some((server, request)) => {
            state.reach.provisional = state.lsp.manager.status(server, root).is_none();
            let id = state.lsp.manager.request(None, server, root, request);
            state.reach.asking = Some((key.as_str().to_owned(), id, server));
        }
        // A directory, a file with no server, a construct not read yet (it
        // is asked about once it is): nothing to ask now.
        None if super::actions::scene_of(state).construct(&key).is_some() => {
            state.reach.discovered.insert(key.as_str().to_owned(), Vec::new());
            state.reach.discoveries += 1;
        }
        None => {}
    }
}

fn install(state: &mut AppState, reading: Reading, kept: Kept) {
    state.deps.set_reach(&mut state.lsp.manager, &reading.wanted);
    state.reach.reading = Some(reading);
    state.reach.installed += 1;
    state.reach.kept = Some(kept);
}

/// Keeps the reading with what the app shows: called every frame. With the
/// tray closed nothing is read and what was read is let go of.
pub fn refresh(state: &mut AppState) {
    profiling::function_scope!();
    let root = state.loaded_dir.clone().filter(|_| state.trace.is_some());
    let Some(root) = root else {
        if !state.reach.is_idle() || state.reach.behind {
            let inline = state.reach.inline;
            let disk = state.reach.disk;
            let started = state.reach.started;
            let installed = state.reach.installed + 1;
            state.reach = Reach { inline, disk, started, installed, ..Reach::default() };
            state.deps.set_reach(&mut state.lsp.manager, &[]);
        }
        return;
    };
    if state.reach.poll()
        && let Some(reading) = &state.reach.reading
    {
        let wanted = reading.wanted.clone();
        state.deps.set_reach(&mut state.lsp.manager, &wanted);
    }
    discover(state, &root);
    if state.reach.inline {
        // The tests see the answer on the frame that asked.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.reach.asking.is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(1));
            for (id, response) in state.lsp.manager.poll() {
                if let Some(response) = state.reach.receive(id, response)
                    && let Some(response) = state.lsp.receive(id, response)
                {
                    state.deps.receive(&mut state.lsp.manager, id, response);
                }
            }
        }
        // No answer in time is no file: the construct is not asked about again.
        if let Some((key, _, _)) = state.reach.asking.take() {
            state.reach.discovered.insert(key, Vec::new());
            state.reach.discoveries += 1;
        }
    }
    // Handing files to the indexer counts as an answer: read once more.
    for _ in 0..4 {
        folder_of(state);
        let stamp = stamp_of(state);
        state.reach.behind = state.reach.reading.as_ref().is_none_or(|reading| reading.stamp != stamp);
        if !state.reach.behind || state.reach.job.is_some() {
            return;
        }
        // Answers come in bursts while a server indexes: the files are not
        // read again for each of them, but when they stop or after a while.
        let only_answers = state.reach.reading.as_ref().is_some_and(|reading| Stamp { answers: stamp.answers, ..reading.stamp } == stamp);
        if only_answers
            && !state.reach.inline
            && state.deps.is_waiting()
            && state.reach.last_start.is_some_and(|start| start.elapsed() < ANSWERS_SETTLE)
        {
            return;
        }
        state.reach.last_start = Some(std::time::Instant::now());
        let input = input_of(state, &root, stamp);
        state.reach.started += 1;
        let kept = state.reach.kept.take().unwrap_or_default();
        if !state.reach.inline {
            let (sender, receiver) = mpsc::channel();
            state.reach.job = Some(receiver);
            let spawned = std::thread::Builder::new().name("trace-reach".into()).spawn(move || {
                let _ = sender.send(read(input, kept));
            });
            if let Err(error) = spawned {
                tracing::error!(%error, "no thread for the trace reach");
                state.reach.job = None;
            }
            return;
        }
        let (reading, kept) = read(input, kept);
        install(state, reading, kept);
    }
    let stamp = stamp_of(state);
    state.reach.behind = state.reach.reading.as_ref().is_none_or(|reading| reading.stamp != stamp);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::relations::RelationKind;
    use crate::model::ConstructKey;

    fn project() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("web")).unwrap();
        std::fs::write(root.join("web/a.ts"), "export const a = 1;\n").unwrap();
        std::fs::write(root.join("web/app.ts"), "import { a } from './a';\nconsole.log(a);\n").unwrap();
        std::fs::write(root.join("web/other.ts"), "import { a } from './a';\n").unwrap();
        (dir, root)
    }

    fn input(root: &Path, open: &[&str], trail: &[&str]) -> Input {
        let folder: Vec<PathBuf> = ["web/a.ts", "web/app.ts", "web/other.ts"].iter().map(|file| root.join(file)).collect();
        let open: Vec<OpenFile> = open
            .iter()
            .enumerate()
            .map(|(at, file)| OpenFile { id: at as u64 + 1, path: root.join(file), text: Arc::from(std::fs::read_to_string(root.join(file)).unwrap()), constructs: None })
            .collect();
        // The stamp says which files are open, as the app's does.
        let stamp = Stamp { open: open.iter().fold(0, |acc, file: &OpenFile| acc ^ closed_id(&file.path)), ..Stamp::default() };
        Input { stamp, root: root.to_path_buf(), folder, open, uses: Vec::new(), disk: DiskChange::default(), trail: trail.iter().map(|file| root.join(file)).collect(), discovered: Vec::new() }
    }

    #[test]
    fn the_text_of_an_open_file_is_copied_for_a_reading_only_when_it_is_another() {
        let (_dir, root) = project();
        let mut state = AppState { loaded_dir: Some(root.clone()), ..Default::default() };
        state.lsp.manager.set_launcher(Arc::new(|_, _| Err("no server in unit tests".into())));
        let (a, app) = (crate::workspace::open_file(&mut state, &root.join("web/a.ts")), crate::workspace::open_file(&mut state, &root.join("web/app.ts")));
        let text_of = |input: &Input, id: u64| input.open.iter().find(|file| file.id == id).unwrap().text.clone();
        let first = input_of(&mut state, &root, Stamp::default());
        let second = input_of(&mut state, &root, Stamp::default());
        assert!(Arc::ptr_eq(&text_of(&first, a), &text_of(&second, a)) && Arc::ptr_eq(&text_of(&first, app), &text_of(&second, app)), "nothing changed: no copy");

        state.node_store.replace_content(app, "console.log(2);\n".into());
        let third = input_of(&mut state, &root, Stamp::default());
        assert_eq!(&*text_of(&third, app), "console.log(2);\n", "the file edited is copied");
        assert!(Arc::ptr_eq(&text_of(&first, a), &text_of(&third, a)), "the other one is not");

        // A file that is closed is forgotten.
        state.node_store.file_nodes.remove(&a);
        input_of(&mut state, &root, Stamp::default());
        assert!(!state.reach.texts.contains_key(&a) && state.reach.texts.contains_key(&app));
    }

    #[test]
    fn a_change_on_disk_reads_again_the_files_it_names_and_keeps_the_rest() {
        let (_dir, root) = project();
        let (app, other) = (root.join("web/app.ts"), root.join("web/other.ts"));
        let importers = |reading: &Reading| -> Vec<String> {
            let mut files: Vec<String> = reading.relations.inbound(&ConstructKey::new("web/a.ts")).iter().map(|relation| relation.source.file_part().to_owned()).collect();
            files.sort();
            files
        };
        let (reading, kept) = read(input(&root, &["web/a.ts"], &["web/a.ts"]), Kept::default());
        assert_eq!(importers(&reading), ["web/app.ts", "web/other.ts"]);
        let (text_before, constructs_before) = (kept.texts[&other].clone(), kept.constructs[&other].clone());

        // app.ts no longer imports a.ts, and the watcher says app.ts changed.
        std::fs::write(&app, "console.log(1);\n").unwrap();
        let mut next = input(&root, &["web/a.ts"], &["web/a.ts"]);
        next.stamp.disk = 1;
        next.disk.paths = vec![app.clone()];
        let (reading, kept) = read(next, kept);
        assert_eq!(importers(&reading), ["web/other.ts"], "the file named was read again");
        assert_eq!(&*kept.texts[&app], "console.log(1);\n");
        assert!(Arc::ptr_eq(&kept.texts[&other], &text_before), "the text of the other closed file is the one kept");
        assert!(Arc::ptr_eq(&kept.constructs[&other], &constructs_before), "and so are its constructs");

        // A file that changed without being named is not read: only the
        // named ones are.
        std::fs::write(&other, "export {};\n").unwrap();
        let mut next = input(&root, &["web/a.ts"], &["web/a.ts"]);
        next.stamp.disk = 2;
        let (reading, kept) = read(next, kept);
        assert_eq!(importers(&reading), ["web/other.ts"]);

        // With nothing said of which files changed, every one is read again.
        let mut next = input(&root, &["web/a.ts"], &["web/a.ts"]);
        next.stamp.disk = 3;
        next.disk.everything = true;
        let (reading, _) = read(next, kept);
        assert!(importers(&reading).is_empty(), "{:?}", importers(&reading));
    }

    #[test]
    fn the_imports_of_closed_files_are_relations_and_the_ones_between_open_files_are_left_to_the_edges() {
        let (_dir, root) = project();
        let (reading, kept) = read(input(&root, &["web/a.ts"], &["web/a.ts"]), Kept::default());
        let importers: Vec<&str> = reading.relations.inbound(&ConstructKey::new("web/a.ts")).iter().map(|relation| relation.source.file_part()).collect();
        assert_eq!(importers.len(), 2);
        assert!(importers.contains(&"web/app.ts") && importers.contains(&"web/other.ts"));
        assert!(reading.relations.relations().iter().all(|relation| relation.kind == RelationKind::Import));
        assert_eq!(reading.files_read, 2);
        let app = closed_id(&root.join("web/app.ts"));
        assert!(is_closed_id(app) && !is_closed_id(1));
        assert_eq!(&*reading.closed[&app].text, "import { a } from './a';\nconsole.log(a);\n");
        assert!(reading.wanted.is_empty(), "the traced file imports nothing that is closed");

        // With app.ts open too, its import is an edge of the canvas: not here.
        let (reading, _) = read(input(&root, &["web/a.ts", "web/app.ts"], &["web/a.ts"]), kept);
        let importers: Vec<&str> = reading.relations.inbound(&ConstructKey::new("web/a.ts")).iter().map(|relation| relation.source.file_part()).collect();
        assert_eq!(importers, ["web/other.ts"]);
        assert_eq!(reading.files_read, 1);
    }

    #[test]
    fn the_language_servers_are_asked_about_the_closed_files_of_the_trail_and_what_the_open_ones_import() {
        let (_dir, root) = project();
        // app.ts is open and imports a.ts, which is closed.
        let (reading, kept) = read(input(&root, &["web/app.ts"], &["web/app.ts"]), Kept::default());
        let wanted: Vec<&Path> = reading.wanted.iter().map(|(path, _)| path.as_path()).collect();
        assert_eq!(wanted, [root.join("web/a.ts")]);
        // Stepping into other.ts, closed, asks about it first.
        let (reading, _) = read(input(&root, &["web/app.ts"], &["web/other.ts", "web/app.ts"]), kept);
        let wanted: Vec<&Path> = reading.wanted.iter().map(|(path, _)| path.as_path()).collect();
        assert_eq!(wanted, [root.join("web/other.ts"), root.join("web/a.ts")]);
        assert_eq!((reading.unasked, reading.unread), (0, 0));
        assert!(reading.closed.contains_key(&closed_id(&root.join("web/other.ts"))), "a file of the trail is read even with no relation");
    }

    #[test]
    fn the_names_of_a_construct_are_asked_about_once_each_where_they_are_first_written() {
        let text = "fn solo() {\n    let n = hello(1); // not this\n    hello(n) + é_far::Thing::new(2)\n}\nfn other() {}\n";
        let at = |line, character| Position { line, character };
        // Lines 0 to 3: `fn`, `let` and `new` are keywords, `1` a number,
        // the comment is not code, and the second `hello` and `n` are known.
        assert_eq!(names_in(text, 0, 3), [at(0, 3), at(1, 8), at(1, 12), at(2, 15), at(2, 22)]);
        assert_eq!(names_in(text, 4, 4), [at(4, 3)]);
        assert!(names_in(text, 9, 12).is_empty());
        let many: String = (0..200).map(|n| format!("name{n} ")).collect();
        assert_eq!(names_in(&many, 0, 0).len(), MAX_NAMES);
    }

    #[test]
    fn what_the_language_server_said_a_construct_uses_is_asked_about_before_the_imports() {
        let (_dir, root) = project();
        let mut input = input(&root, &["web/app.ts"], &["web/app.ts"]);
        input.discovered = vec![root.join("web/other.ts"), root.join("web/app.ts")];
        let (reading, _) = read(input, Kept::default());
        let wanted: Vec<&Path> = reading.wanted.iter().map(|(path, _)| path.as_path()).collect();
        assert_eq!(wanted, [root.join("web/other.ts"), root.join("web/a.ts")], "an open file is not handed over");
    }

    #[test]
    fn a_file_too_long_or_past_the_limit_is_counted_as_unread() {
        let (_dir, root) = project();
        std::fs::write(root.join("web/big.ts"), "x".repeat(MAX_FILE_BYTES as usize + 1)).unwrap();
        let mut input = input(&root, &["web/a.ts"], &[]);
        input.folder.push(root.join("web/big.ts"));
        let (reading, _) = read(input, Kept::default());
        assert_eq!((reading.files_read, reading.unread), (2, 1));
    }
}
