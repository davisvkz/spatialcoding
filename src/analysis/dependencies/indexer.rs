//! Background dependency analysis through the language servers.
//!
//! [`DependencyIndexer::rebuild`] asks the server of every open file for its
//! symbols; each answer queues one references request per picked symbol.
//! Answers are cached per file content, so opening another file only asks
//! about the new one: the cached references already cover the whole
//! workspace. At most [`MAX_IN_FLIGHT`] requests per server are queued at
//! once, so the LSP tab's own requests are never stuck behind hundreds of
//! these. Answers given while the server was still starting or indexing may be
//! incomplete; such files are asked again once the server is ready.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use super::local::{self, ImportIssues, LocalAnalysis};
use super::{DependencyLink, LineSpan, OpenFilePaths, OpenFiles, StatementFinder, Uses, byte_offset, pick_symbols, usage_occurrences};
use crate::analysis::lsp::manager::{LspManager, LspRequest, LspResponse, RequestId, ServerStatus};
use crate::analysis::lsp::{Location, LspSymbol, Position, ServerId, server_for};

/// Requests of the indexer waiting on one server at a time.
pub const MAX_IN_FLIGHT: usize = 4;

/// How long a server must stay Ready, without going back to indexing, for
/// its indexing to count as finished. rust-analyzer turns Ready and busy
/// again several times while it loads a workspace.
pub const READY_SETTLE: std::time::Duration = std::time::Duration::from_secs(3);

/// How long one call of [`DependencyIndexer::links`] may spend working out
/// the links of held servers ahead of time; the rest waits for later calls.
const WARM_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

struct SymbolEntry {
    symbol: LspSymbol,
    label: String,
    definition: LineSpan,
    position: Position,
    /// End of the symbol name (selection_range.end), for inline highlight.
    name_end: Position,
    references: Option<Vec<Location>>,
    /// `references` are from an earlier pass and are being asked again:
    /// they keep drawing until the new answer replaces them (decision-93).
    outdated: bool,
    /// Unique to what this symbol says (its place, kind and uses): a new one
    /// whenever its file's symbols or its references are answered, so the
    /// links worked out from it are kept until then (see `links`).
    revision: u64,
}

/// A revision no symbol has had.
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

struct FileEntry {
    hash: u64,
    server: ServerId,
    language_id: &'static str,
    text: String,
    /// `None` while the symbols are on their way.
    symbols: Option<Result<Vec<SymbolEntry>, String>>,
    /// Some answer came while the server was not ready.
    stale: bool,
    /// Already asked again after a stale answer.
    retried: bool,
}

impl FileEntry {
    fn answered(&self) -> bool {
        match &self.symbols {
            None => false,
            Some(Err(_)) => true,
            Some(Ok(symbols)) => symbols.iter().all(|s| s.references.is_some() && !s.outdated),
        }
    }

    /// Whether some symbol's references are from an earlier pass.
    fn has_outdated(&self) -> bool {
        matches!(&self.symbols, Some(Ok(symbols)) if symbols.iter().any(|s| s.outdated))
    }

    fn symbols(&self) -> &[SymbolEntry] {
        self.symbols
            .as_ref()
            .and_then(|result| result.as_deref().ok())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
enum Job {
    Symbols { path: PathBuf, hash: u64 },
    References { path: PathBuf, hash: u64, index: usize },
}

impl Job {
    fn file(&self) -> (&Path, u64) {
        match self {
            Job::Symbols { path, hash } | Job::References { path, hash, .. } => (path, *hash),
        }
    }
}

/// Progress of one language server, for the Edges tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProgress {
    pub server: ServerId,
    pub files: usize,
    pub done: usize,
    pub status: Option<ServerStatus>,
    /// Why the symbols of a file could not be read (a missing server).
    pub error: Option<String>,
    /// Its edges are held until it finishes indexing (see `set_hold_until_ready`).
    pub held: bool,
    /// What the server says it is doing while it is busy: the title and
    /// message of its work-done progress (TASK-149).
    pub activity: Option<String>,
}

/// An exact definition or reference name from LSP, with UTF-16 converted to
/// byte columns for the canvas's measured glyph layout. No text-name guessing.
pub struct SymbolOccurrence<'a> {
    pub definition_path: &'a Path,
    pub symbol: &'a LspSymbol,
    pub name_span: (usize, usize, usize),
    pub definition_name_span: (usize, usize, usize),
}

#[derive(Default)]
pub struct DependencyIndexer {
    local: LocalAnalysis,
    parse_cache: local::ParseCache,
    open_paths: OpenFilePaths,
    /// The folder's files, which local imports may resolve to.
    workspace_index: std::sync::Arc<super::WorkspaceIndex>,
    root: Option<PathBuf>,
    files: HashMap<PathBuf, FileEntry>,
    /// The requests to send, each with its server.
    queue: VecDeque<(ServerId, Job)>,
    /// How many requests of each server are in `queue`, so that sending
    /// stops as soon as no server with requests waiting has room.
    queued: HashMap<ServerId, usize>,
    in_flight: HashMap<RequestId, Job>,
    changed: bool,
    /// Files read for the trace tray that are not on the canvas, with the
    /// hash of their text (see [`Self::set_reach`]).
    reach: HashMap<PathBuf, u64>,
    /// Grows when what is known of the uses of a symbol changes, in an open
    /// file or not, for whoever reads past the open files.
    answers: u64,
    /// A server's edges stay off the canvas until it is in `ready`.
    hold_until_ready: bool,
    /// The servers whose edges are released: they finished indexing, or a
    /// full pass over their files, since this folder was opened.
    ready: HashSet<ServerId>,
    /// Since when each server not yet released has been Ready without a break.
    ready_since: HashMap<ServerId, std::time::Instant>,
    /// The language-server links of each target file, kept while nothing
    /// they are read from changes (see [`Self::links`]).
    target_links: std::sync::Mutex<HashMap<PathBuf, TargetLinks>>,
}

/// The links whose definitions are in one file, by symbol, and what they
/// were read from.
struct TargetLinks {
    /// The file's text hash and the open files' fingerprint.
    key: (u64, u64),
    /// The links of each symbol, by its revision, each with the line of its
    /// exact use (for its source label).
    symbols: HashMap<u64, Vec<(DependencyLink, usize)>>,
}

/// What the servers said of one symbol whose uses go past the open files.
#[derive(Debug, Clone)]
pub struct SymbolUses {
    /// The file that defines it.
    pub target: PathBuf,
    pub label: String,
    pub definition: LineSpan,
    pub name_span: Option<(usize, usize, usize)>,
    pub references: Vec<Location>,
}

fn hash_text(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl DependencyIndexer {
    /// Makes the analysis cover exactly `files` (`(node path, content)` of
    /// the open file nodes) of the project at `root`.
    pub fn rebuild(&mut self, manager: &mut LspManager, root: &Path, files: &[(&Path, &str)]) {
        if self.root.as_deref() != Some(root) {
            // A new project starts over, but the folder's files were handed in
            // for it just before this call.
            *self = Self {
                root: Some(root.to_path_buf()),
                workspace_index: self.workspace_index.clone(),
                hold_until_ready: self.hold_until_ready,
                ..Self::default()
            };
        }
        self.refresh_local_snapshot(root, files);
        let reach = &self.reach;
        let known = self.files.len();
        self.files.retain(|path, entry| {
            reach.get(path) == Some(&entry.hash) || files.iter().any(|(p, text)| *p == path && hash_text(text) == entry.hash)
        });
        self.answers += u64::from(self.files.len() != known);
        for (path, text) in files {
            if self.files.contains_key(*path) {
                continue;
            }
            let Some((server, language_id)) = server_for(path) else {
                continue;
            };
            let hash = hash_text(text);
            self.files.insert(
                path.to_path_buf(),
                FileEntry {
                    hash,
                    server,
                    language_id,
                    text: text.to_string(),
                    symbols: None,
                    stale: false,
                    retried: false,
                },
            );
            self.enqueue(server, Job::Symbols { path: path.to_path_buf(), hash });
        }
        self.changed = true;
        self.pump(manager);
    }

    /// Also reads `files`, which are not on the canvas, so that what they
    /// define has its uses known: the trace tray follows a construct into a
    /// closed file. They make no edge; [`Self::links`] leaves them out. Files
    /// read before and not listed now are forgotten.
    pub fn set_reach(&mut self, manager: &mut LspManager, files: &[(PathBuf, std::sync::Arc<str>)]) {
        let reach: HashMap<PathBuf, u64> = files.iter().map(|(path, text)| (path.clone(), hash_text(text))).collect();
        if reach == self.reach {
            return;
        }
        self.reach = reach;
        let (reach, open) = (&self.reach, &self.open_paths);
        let known = self.files.len();
        self.files.retain(|path, entry| is_open_target(open, path) || reach.get(path) == Some(&entry.hash));
        // What a forgotten file defined has no uses any more.
        self.answers += u64::from(self.files.len() != known);
        for (path, text) in files {
            if self.files.contains_key(path) {
                continue;
            }
            let Some((server, language_id)) = server_for(path) else { continue };
            let hash = hash_text(text);
            self.files.insert(path.clone(), FileEntry { hash, server, language_id, text: text.to_string(), symbols: None, stale: false, retried: false });
            self.enqueue(server, Job::Symbols { path: path.clone(), hash });
        }
        self.pump(manager);
    }

    /// Grows when an answer changes what is known of the uses of a symbol,
    /// whether or not it changes an edge; an answer that says what was known
    /// does not count.
    pub fn answers(&self) -> u64 {
        self.answers
    }

    /// The symbols with a use or a definition in a file that is not open.
    pub fn uses_beyond_open(&self) -> Vec<SymbolUses> {
        let mut out = Vec::new();
        let mut files: Vec<(&PathBuf, &FileEntry)> = self.files.iter().collect();
        files.sort_by_key(|(path, _)| *path);
        for (target, entry) in files {
            let target_open = is_open_target(&self.open_paths, target);
            for symbol in entry.symbols() {
                let Some(references) = &symbol.references else { continue };
                let beyond = |location: &Location| location.path != *target && (!target_open || self.open_paths.get(&location.path).is_none());
                if !references.iter().any(beyond) {
                    continue;
                }
                out.push(SymbolUses {
                    target: target.clone(),
                    label: symbol.label.clone(),
                    definition: symbol.definition,
                    name_span: Self::name_byte_span(&entry.text, symbol.position, symbol.name_end),
                    references: references.clone(),
                });
            }
        }
        out
    }

    /// Recompute local evidence when canvas membership changes, independently of LSP jobs.
    pub(crate) fn refresh_local_snapshot(&mut self, root: &Path, files: &[(&Path, &str)]) {
        self.open_paths = OpenFilePaths::new(files.iter().map(|&(path, _)| path));
        let open = OpenFiles::using_paths(files.iter().copied(), &self.open_paths).with_index(&self.workspace_index);
        self.local = local::analyze(root, &open, &mut self.parse_cache);
    }

    /// The files of the folder the next local analysis may resolve imports to
    /// (set before [`Self::rebuild`] or [`Self::refresh_local_snapshot`]).
    pub(crate) fn set_workspace_index(&mut self, index: std::sync::Arc<super::WorkspaceIndex>) {
        self.workspace_index = index;
    }

    /// Forgets what the local analysis found of each file (not their syntax
    /// trees): files appeared or vanished on disk, and a recorded answer does
    /// not show what a symbolic link now points to.
    pub(crate) fn forget_local_analyses(&mut self) {
        self.parse_cache.forget_analyses();
    }

    pub(crate) fn clear_local_snapshot(&mut self) {
        self.open_paths = OpenFilePaths::default();
        self.workspace_index = Default::default();
        self.local = LocalAnalysis::default();
        self.parse_cache = local::ParseCache::default();
    }

    /// The imports of the open files that gave no link, and why.
    pub(crate) fn import_issues(&self) -> &ImportIssues {
        &self.local.issues
    }

    pub(crate) fn open_files<'a>(&'a self, files: impl IntoIterator<Item = (&'a Path, &'a str)>) -> OpenFiles<'a> {
        OpenFiles::using_paths(files, &self.open_paths)
    }

    /// Takes an answer of the language servers if it belongs to the
    /// indexer; other answers are handed back.
    pub fn receive(
        &mut self,
        manager: &mut LspManager,
        id: RequestId,
        response: LspResponse,
    ) -> Option<LspResponse> {
        let Some(job) = self.in_flight.remove(&id) else {
            return Some(response);
        };
        let (path, hash) = job.file();
        let root = self.root.clone().unwrap_or_default();
        let mut source_labels_changed = false;
        if let Some(entry) = self.files.get_mut(path).filter(|e| e.hash == hash) {
            if matches!(
                manager.status(entry.server, &root),
                Some(ServerStatus::Starting | ServerStatus::Indexing)
            ) {
                entry.stale = true;
            }
            match (&job, response) {
                (Job::Symbols { path, hash }, LspResponse::Symbols(Ok(symbols))) => {
                    let mut picked: Vec<SymbolEntry> = pick_symbols(&symbols)
                        .into_iter()
                        .map(|s| SymbolEntry {
                            symbol: s.clone(),
                            label: s.kind.label().to_string(),
                            definition: LineSpan::of_range(s.range),
                            position: s.selection_range.start,
                            name_end: s.selection_range.end,
                            references: None,
                            outdated: false,
                            revision: next_revision(),
                        })
                        .collect();
                    // Asked again: each symbol keeps the references of the
                    // symbol at the same place until its new answer arrives.
                    let before = visible(&self.open_paths, path, entry.symbols());
                    for symbol in &mut picked {
                        if let Some(old) = entry.symbols().iter().find(|old| old.position == symbol.position && old.references.is_some()) {
                            symbol.references = old.references.clone();
                            symbol.outdated = true;
                            // The same symbol with the same uses: what was
                            // worked out from it still holds.
                            if label_span(old) == label_span(symbol) && old.name_end == symbol.name_end {
                                symbol.revision = old.revision;
                            }
                        }
                    }
                    let after = visible(&self.open_paths, path, &picked);
                    for index in 0..picked.len() {
                        self.queue.push_back((entry.server, Job::References { path: path.clone(), hash: *hash, index }));
                    }
                    *self.queued.entry(entry.server).or_default() += picked.len();
                    source_labels_changed = !entry.symbols().iter().map(label_span)
                        .eq(picked.iter().map(label_span));
                    self.changed |= before != after;
                    // What is known of the uses changes only if a symbol that had
                    // them is gone; the others keep theirs until answered.
                    let forgotten = entry
                        .symbols()
                        .iter()
                        .any(|old| old.references.is_some() && !picked.iter().any(|new| new.position == old.position));
                    self.answers += u64::from(forgotten);
                    entry.symbols = Some(Ok(picked));
                }
                (Job::Symbols { .. }, LspResponse::Symbols(Err(err))) if entry.has_outdated() => {
                    // A failed retry is no evidence that the uses are gone:
                    // what was known stays, and counts as the answer.
                    tracing::debug!(path = %path.display(), error = %err, "symbols failed on a retry; keeping the earlier answer");
                    if let Some(Ok(symbols)) = &mut entry.symbols {
                        symbols.iter_mut().for_each(|symbol| symbol.outdated = false);
                    }
                }
                (Job::Symbols { .. }, LspResponse::Symbols(Err(err))) => {
                    source_labels_changed = !entry.symbols().is_empty();
                    self.changed |= has_open_references(&self.open_paths, path, entry.symbols());
                    self.answers += u64::from(entry.symbols().iter().any(|symbol| symbol.references.is_some()));
                    entry.symbols = Some(Err(err));
                }
                (Job::References { index, .. }, LspResponse::References(result)) => {
                    if let Some(Ok(symbols)) = &mut entry.symbols
                        && let Some(symbol) = symbols.get_mut(*index)
                    {
                        let mut references = match result {
                            Ok(references) => references,
                            // A failed retry keeps what the earlier pass found.
                            Err(err) if symbol.outdated => {
                                tracing::debug!(path = %path.display(), error = %err, "references failed on a retry; keeping the earlier answer");
                                symbol.references.clone().unwrap_or_default()
                            }
                            Err(err) => {
                                tracing::debug!(path = %path.display(), error = %err, "references failed");
                                Vec::new()
                            }
                        };
                        references.sort_unstable();
                        if is_open_target(&self.open_paths, path) {
                            let is_cross_file = |location: &&Location| {
                                is_open_reference(&self.open_paths, path, location)
                            };
                            self.changed |= !references
                                .iter()
                                .filter(is_cross_file)
                                .eq(symbol.references.iter().flatten().filter(is_cross_file));
                        }
                        // A symbol nothing uses is the same as one not answered
                        // about yet, for who reads the uses.
                        let known = symbol.references.as_deref().unwrap_or_default();
                        self.answers += u64::from(known != references.as_slice());
                        symbol.references = Some(references);
                        symbol.outdated = false;
                        symbol.revision = next_revision();
                    }
                }
                _ => {}
            }
        }
        if source_labels_changed && !self.changed {
            self.changed = self.is_reference_source(path);
        }
        self.pump(manager);
        None
    }

    /// Asks again, once, the files answered while their server was busy
    /// starting or indexing, now that it is ready.
    pub fn tick(&mut self, manager: &mut LspManager) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut again = Vec::new();
        for (path, entry) in &mut self.files {
            if !entry.stale || entry.retried || !entry.answered() {
                continue;
            }
            let status = manager.status(entry.server, &root);
            if matches!(status, Some(ServerStatus::Failed(_)) | None) {
                entry.stale = false;
            } else if status == Some(ServerStatus::Ready) {
                again.push(path.clone());
            }
        }
        for path in again {
            self.ask_again(&path);
        }
        self.pump(manager);
        self.release_finished(manager, &root);
    }

    /// Holds a server's edges off the canvas until it has finished indexing:
    /// Ready, and then Ready for [`READY_SETTLE`] without a break or every
    /// one of its files answered (`hold_until_ready`, the Wait for indexing
    /// setting). Files answering while it still works do not release it
    /// (decision-210). Answers
    /// given while it indexes may be incomplete. Edges found by reading the
    /// syntax are never held, and a released server is not held again.
    pub fn set_hold_until_ready(&mut self, on: bool) {
        if self.hold_until_ready != on {
            self.hold_until_ready = on;
            self.changed = true;
        }
    }

    /// Releases the servers that have just finished indexing (Ready for
    /// [`READY_SETTLE`] without a break) or a full pass over their files;
    /// with the hold on, their edges come in now. A released server stays
    /// released when it goes back to work.
    fn release_finished(&mut self, manager: &LspManager, root: &Path) {
        let now = std::time::Instant::now();
        let servers: HashSet<ServerId> = self.files.values().map(|entry| entry.server).collect();
        for server in servers {
            if self.ready.contains(&server) {
                continue;
            }
            let status = manager.status(server, root);
            let files = self.files.values().filter(|entry| entry.server == server);
            let pending = self.queued.get(&server).is_some_and(|&n| n > 0)
                || self.in_flight.values().any(|job| self.files.get(job.file().0).is_some_and(|entry| entry.server == server));
            let finished = finished_pass(status.clone(), files, pending);
            let mut since = self.ready_since.get(&server).copied();
            if release_due(status, &mut since, finished, now) {
                self.ready.insert(server);
                self.ready_since.remove(&server);
                self.changed |= self.hold_until_ready;
            } else {
                match since {
                    Some(since) => self.ready_since.insert(server, since),
                    None => self.ready_since.remove(&server),
                };
            }
        }
    }

    /// Whether `server`'s edges are on the canvas now.
    fn shows(&self, server: ServerId) -> bool {
        !self.hold_until_ready || self.ready.contains(&server)
    }

    /// Asks `path` again for its symbols and their uses, once, without
    /// forgetting what is known: its references are marked outdated and keep
    /// drawing until the new answers replace them, so nothing on the canvas
    /// changes now (decision-93).
    fn ask_again(&mut self, path: &Path) {
        let Some(entry) = self.files.get_mut(path) else { return };
        entry.stale = false;
        entry.retried = true;
        if let Some(Ok(symbols)) = &mut entry.symbols {
            for symbol in symbols.iter_mut().filter(|symbol| symbol.references.is_some()) {
                symbol.outdated = true;
            }
        }
        let (hash, server) = (entry.hash, entry.server);
        self.enqueue(server, Job::Symbols { path: path.to_path_buf(), hash });
    }

    fn enqueue(&mut self, server: ServerId, job: Job) {
        self.queue.push_back((server, job));
        *self.queued.entry(server).or_default() += 1;
    }

    // A file's symbols also provide the source label for edges produced by
    // other files' reference answers.
    fn is_reference_source(&self, path: &Path) -> bool {
        if !is_open_target(&self.open_paths, path) {
            return false;
        }
        self.files.iter().any(|(target, entry)| {
            target != path
                && is_open_target(&self.open_paths, target)
                && entry.symbols().iter().any(|symbol| {
                    symbol.references.iter().flatten().any(|location| {
                        self.open_paths.get(&location.path) == Some(path)
                    })
                })
        })
    }

    /// Sends queued requests while their server has room.
    fn pump(&mut self, manager: &mut LspManager) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut busy: HashMap<ServerId, usize> = HashMap::new();
        for job in self.in_flight.values() {
            if let Some(entry) = self.files.get(job.file().0) {
                *busy.entry(entry.server).or_default() += 1;
            }
        }
        // Walking the whole queue for each answer cost tens of milliseconds a
        // frame with thousands of references queued (TASK-133): stop once no
        // server with requests waiting has room.
        let room = |busy: &HashMap<ServerId, usize>, queued: &HashMap<ServerId, usize>| {
            queued.iter().any(|(server, &n)| n > 0 && busy.get(server).copied().unwrap_or(0) < MAX_IN_FLIGHT)
        };
        let mut waiting = VecDeque::new();
        while room(&busy, &self.queued) {
            let Some((server, job)) = self.queue.pop_front() else { break };
            if busy.get(&server).copied().unwrap_or(0) >= MAX_IN_FLIGHT {
                waiting.push_back((server, job));
                continue;
            }
            if let Some(n) = self.queued.get_mut(&server) {
                *n = n.saturating_sub(1);
            }
            let (path, hash) = job.file();
            let Some(entry) = self.files.get(path).filter(|e| e.hash == hash) else {
                continue;
            };
            let count = busy.entry(entry.server).or_default();
            let request = match &job {
                Job::Symbols { path, .. } => LspRequest::Symbols {
                    path: path.clone(),
                    language_id: entry.language_id,
                    text: entry.text.clone(),
                },
                Job::References { path, index, .. } => {
                    let Some(Ok(symbols)) = &entry.symbols else { continue };
                    let Some(symbol) = symbols.get(*index) else { continue };
                    LspRequest::References {
                        path: path.clone(),
                        language_id: entry.language_id,
                        text: entry.text.clone(),
                        position: symbol.position,
                    }
                }
            };
            *count += 1;
            let id = manager.request(None, entry.server, &root, request);
            self.in_flight.insert(id, job);
        }
        waiting.append(&mut self.queue);
        self.queue = waiting;
    }

    /// True while requests are queued or on their way, or files answered by a
    /// busy server wait to be asked again.
    pub fn is_waiting(&self) -> bool {
        !self.queue.is_empty()
            || !self.in_flight.is_empty()
            || self.files.values().any(|e| e.stale && !e.retried)
    }

    /// True once after the open-file graph may have changed.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// Names on one displayed line. Definitions are available even when there
    /// are no cross-file edges; references retain the server's exact ranges
    /// (including import aliases). Called on a canvas click, not every frame.
    pub fn symbol_occurrences(&self, path: &Path, line: usize) -> Vec<SymbolOccurrence<'_>> {
        let Some(source) = self.files.get(path) else { return Vec::new() };
        let canonical = std::fs::canonicalize(path).ok();
        let same_path = |other: &Path| other == path || canonical.as_deref() == Some(other);
        let mut out = Vec::new();
        for (definition_path, entry) in &self.files {
            let Some(Ok(symbols)) = &entry.symbols else { continue };
            for symbol in symbols {
                let Some(definition_name_span) = Self::name_byte_span(
                    &entry.text, symbol.position, symbol.name_end,
                ) else { continue };
                let mut push = |name_span| out.push(SymbolOccurrence {
                    definition_path,
                    symbol: &symbol.symbol,
                    name_span,
                    definition_name_span,
                });
                if same_path(definition_path) && symbol.position.line == line {
                    push(definition_name_span);
                }
                for reference in symbol.references.iter().flatten() {
                    if reference.range.start.line == line && same_path(&reference.path)
                        && let Some(span) = Self::name_byte_span(
                            &source.text, reference.range.start, reference.range.end,
                        )
                    {
                        push(span);
                    }
                }
            }
        }
        // A declaration may also be returned as a reference by the server.
        out.sort_by_key(|o| (o.name_span, o.definition_path, o.definition_name_span));
        out.dedup_by(|a, b| a.name_span == b.name_span
            && a.definition_path == b.definition_path
            && a.definition_name_span == b.definition_name_span);
        out
    }

    /// Every link between the open files known so far, and the language
    /// server's links inside one open file (`source == target`), which only
    /// the relations between constructs read (decision-207).
    ///
    /// The language-server links of each symbol are worked out once and kept
    /// while the symbol's answer, its file's text and the open files are the
    /// same, so an answer about one symbol works out that symbol's links
    /// only. Before, every answer worked out every link again and parsed every
    /// file that uses a symbol, about 0.4 s on the UI thread for this
    /// repository (TASK-133). The source labels (which read the symbols of
    /// other files) and the imports said twice are settled on the whole list.
    pub fn links(&self, open: &OpenFiles) -> Vec<DependencyLink> {
        profiling::function_scope!();
        use crate::edges::style::RelationshipType;
        let fingerprint = open_fingerprint(open);
        let mut targets: Vec<(&PathBuf, &FileEntry)> = self.files.iter().collect();
        targets.sort_by_key(|(path, _)| *path);
        let mut out: Vec<_> = self.local.links.iter().filter(|l| open.get(&l.source).is_some() && open.get(&l.target).is_some()).cloned().collect();
        let syntax_imports: HashSet<(PathBuf, PathBuf, LineSpan)> = out
            .iter()
            .filter(|l| l.relationship == RelationshipType::Imports)
            .map(|l| (l.source.clone(), l.target.clone(), l.usage))
            .collect();
        let mut cache = self.target_links.lock().unwrap_or_else(|e| e.into_inner());
        let mut finder: Option<StatementFinder> = None;
        let mut seen = HashSet::new();
        let warm_until = std::time::Instant::now() + WARM_BUDGET;
        for (target, entry) in targets {
            let Some(Ok(symbols)) = &entry.symbols else { continue };
            if !open.contains_path(target) {
                continue;
            }
            // A held server's links are worked out as its answers come, so
            // that releasing it does not work them all out in one frame.
            let shown = self.shows(entry.server);
            seen.insert(target.clone());
            let key = (entry.hash, fingerprint);
            let cached = cache.entry(target.clone()).or_insert_with(|| TargetLinks { key, symbols: HashMap::new() });
            if cached.key != key {
                *cached = TargetLinks { key, symbols: HashMap::new() };
            }
            let mut revisions = HashSet::new();
            // An import of this file said by two of its symbols is drawn once.
            let mut imports: HashSet<(PathBuf, LineSpan)> = HashSet::new();
            for symbol in symbols.iter().filter(|symbol| symbol.references.is_some()) {
                revisions.insert(symbol.revision);
                // Nothing of a held server is drawn, so its links can wait.
                if !shown && !cached.symbols.contains_key(&symbol.revision) && std::time::Instant::now() > warm_until {
                    continue;
                }
                let links = cached.symbols.entry(symbol.revision).or_insert_with(|| {
                    let finder = finder.get_or_insert_with(|| StatementFinder::with_known(self.parse_cache.known_trees()));
                    Self::symbol_links(target, &entry.text, symbol, open, finder)
                });
                if !shown {
                    continue;
                }
                for (link, line) in links.iter() {
                    if link.relationship == RelationshipType::Imports
                        && (syntax_imports.contains(&(link.source.clone(), link.target.clone(), link.usage))
                            || !imports.insert((link.source.clone(), link.usage)))
                    {
                        continue;
                    }
                    let mut link = link.clone();
                    link.source_label = self.enclosing_symbol_label(&link.source, *line);
                    out.push(link);
                }
            }
            cached.symbols.retain(|revision, _| revisions.contains(revision));
        }
        cache.retain(|target, _| seen.contains(target));
        out
    }

    /// The language-server links of one symbol defined in `target` (whose
    /// text is `text`), each with the line of its exact use; no source label.
    fn symbol_links(target: &Path, text: &str, symbol: &SymbolEntry, open: &OpenFiles, finder: &mut StatementFinder) -> Vec<(DependencyLink, usize)> {
        let Some(references) = &symbol.references else { return Vec::new() };
        let name_span = Self::name_byte_span(text, symbol.position, symbol.name_end);
        usage_occurrences(target, references, open, finder, Uses::WithOwnFile(symbol.definition))
            .into_iter()
            .map(|usage| {
                let (relationship, source_name_span) = match open.get(&usage.source) {
                    Some((_, source_text)) => (
                        finder.relationship_at(&usage.source, source_text, usage.range.start.line, usage.range.start.character),
                        finder.name_span(&usage.source, source_text, usage.range.start, usage.range.end),
                    ),
                    None => (Default::default(), None),
                };
                let line = usage.range.start.line;
                let link = DependencyLink {
                    evidence: super::LinkEvidence::LanguageServer,
                    relationship,
                    source: usage.source,
                    target: target.to_path_buf(),
                    label: symbol.label.clone(),
                    source_label: None,
                    usage: usage.span,
                    definition: symbol.definition,
                    name_span,
                    source_name_span,
                    kind: crate::edges::edge_store::EdgeKind::Direct,
                };
                (link, line)
            })
            .collect()
    }

    /// Kind label of the picked symbol in `source` whose definition encloses
    /// `line`, for the bi-color gradient. Innermost wins (a method inside a
    /// struct), falling back to the enclosing top-level symbol.
    fn enclosing_symbol_label(&self, source: &Path, line: usize) -> Option<String> {
        let entry = self.files.get(source)?;
        let Some(Ok(symbols)) = &entry.symbols else {
            return None;
        };
        let mut best: Option<&SymbolEntry> = None;
        for sym in symbols {
            if sym.definition.start <= line && line <= sym.definition.end {
                let span = sym.definition.end.saturating_sub(sym.definition.start);
                let best_span = best
                    .map(|b| b.definition.end.saturating_sub(b.definition.start))
                    .unwrap_or(usize::MAX);
                if span <= best_span {
                    best = Some(sym);
                }
            }
        }
        best.map(|s| s.label.clone())
    }

    /// Converts the symbol's selection_range (UTF-16 positions) to
    /// `(line, start_byte_in_line, end_byte_in_line)`.
    fn name_byte_span(
        content: &str,
        start: Position,
        end: Position,
    ) -> Option<(usize, usize, usize)> {
        if start.line != end.line {
            return None;
        }
        let line = start.line;
        let abs_start = byte_offset(content, line, start.character)?;
        let abs_end = byte_offset(content, line, end.character)?;
        let line_start = byte_offset(content, line, 0)?;
        Some((line, abs_start - line_start, abs_end - line_start))
    }

    /// Progress per language server, in [`ServerId`] order.
    pub fn progress(&self, manager: &LspManager) -> Vec<ServerProgress> {
        let mut out: Vec<ServerProgress> = Vec::new();
        for entry in self.files.values() {
            let i = match out.iter().position(|p| p.server == entry.server) {
                Some(i) => i,
                None => {
                    let status = self.root.as_deref().and_then(|r| manager.status(entry.server, r));
                    let activity = self.root.as_deref().and_then(|r| manager.activity(entry.server, r));
                    out.push(ServerProgress {
                        server: entry.server,
                        files: 0,
                        done: 0,
                        status,
                        error: None,
                        held: !self.shows(entry.server),
                        activity,
                    });
                    out.len() - 1
                }
            };
            let p = &mut out[i];
            p.files += 1;
            if entry.answered() {
                p.done += 1;
            }
            if let Some(Err(err)) = &entry.symbols {
                p.error.get_or_insert_with(|| err.clone());
            }
        }
        out.sort_by_key(|p| p.server);
        out
    }
}

/// The links of `uses` that have an end out of the open files: `all` holds
/// the text of every file that may be an end, `is_open` says which are on
/// the canvas. An import the syntax already found (`imports`: source, target
/// and statement) is not said twice. Unlike [`DependencyIndexer::links`],
/// every use is kept: nothing is drawn from these.
pub fn links_beyond(
    uses: &[SymbolUses],
    all: &OpenFiles,
    is_open: &dyn Fn(&Path) -> bool,
    imports: &std::collections::HashSet<(PathBuf, PathBuf, LineSpan)>,
) -> Vec<DependencyLink> {
    let mut finder = StatementFinder::default();
    let mut out = Vec::new();
    for symbol in uses {
        let Some((target, _)) = all.get(&symbol.target) else { continue };
        for usage in super::usage_occurrences_up_to(target, &symbol.references, all, &mut finder, usize::MAX, Uses::WithOwnFile(symbol.definition)) {
            if is_open(&usage.source) && is_open(target) {
                continue;
            }
            let Some((_, text)) = all.get(&usage.source) else { continue };
            let relationship = finder.relationship_at(&usage.source, text, usage.range.start.line, usage.range.start.character);
            if relationship == crate::edges::style::RelationshipType::Imports
                && imports.contains(&(usage.source.clone(), target.to_path_buf(), usage.span))
            {
                continue;
            }
            out.push(DependencyLink {
                evidence: super::LinkEvidence::LanguageServer,
                relationship,
                source_name_span: DependencyIndexer::name_byte_span(text, usage.range.start, usage.range.end),
                source: usage.source,
                target: target.to_path_buf(),
                label: symbol.label.clone(),
                source_label: None,
                usage: usage.span,
                definition: symbol.definition,
                name_span: symbol.name_span,
                kind: crate::edges::edge_store::EdgeKind::Direct,
            });
        }
    }
    out
}

fn label_span(symbol: &SymbolEntry) -> (LineSpan, &str) {
    (symbol.definition, &symbol.label)
}

fn is_open_target(paths: &OpenFilePaths, path: &Path) -> bool {
    paths.get(path) == Some(path)
}

fn is_open_reference(paths: &OpenFilePaths, target: &Path, location: &Location) -> bool {
    paths.get(&location.path).is_some_and(|source| source != target)
}

/// Whether a server with `status` has finished a full pass over `files`
/// (all of its files): it is ready, every file is answered with nothing
/// outdated, none waits to be asked again, and no request of it is `pending`.
fn finished_pass<'a>(status: Option<ServerStatus>, mut files: impl Iterator<Item = &'a FileEntry>, pending: bool) -> bool {
    status == Some(ServerStatus::Ready) && !pending && files.all(|entry| entry.answered() && !(entry.stale && !entry.retried))
}

/// Which files are open and which text each has, cheaply: their paths, the
/// lengths of their texts and where those texts are (a replaced text is a
/// new string), so a list worked out for other open files is not reused.
fn open_fingerprint(open: &OpenFiles) -> u64 {
    open.iter().fold(0u64, |acc, (path, text)| {
        let mut hasher = DefaultHasher::new();
        (path, text.len(), text.as_ptr() as usize).hash(&mut hasher);
        acc ^ hasher.finish()
    })
}

/// Whether a server with `status` is done enough for its edges to show: it
/// has been Ready since `since` for [`READY_SETTLE`], or it has `finished` a
/// full pass. `since` follows the status: set when it turns Ready, cleared
/// when it is anything else.
fn release_due(status: Option<ServerStatus>, since: &mut Option<std::time::Instant>, finished: bool, now: std::time::Instant) -> bool {
    if status != Some(ServerStatus::Ready) {
        *since = None;
        return false;
    }
    let since = *since.get_or_insert(now);
    finished || now.duration_since(since) >= READY_SETTLE
}

/// What the canvas draws of `target`'s symbols: for each symbol with uses in
/// other open files, its label, place and those uses. Two answers that give
/// the same list draw the same edges.
fn visible<'a>(paths: &OpenFilePaths, target: &Path, symbols: &'a [SymbolEntry]) -> Vec<(&'a str, LineSpan, Position, Position, Vec<&'a Location>)> {
    if !is_open_target(paths, target) {
        return Vec::new();
    }
    let mut out: Vec<_> = symbols
        .iter()
        .filter_map(|symbol| {
            let uses: Vec<&Location> = symbol.references.iter().flatten().filter(|location| is_open_reference(paths, target, location)).collect();
            (!uses.is_empty()).then_some((symbol.label.as_str(), symbol.definition, symbol.position, symbol.name_end, uses))
        })
        .collect();
    out.sort_by_key(|symbol| (symbol.2.line, symbol.2.character));
    out
}

fn has_open_references(paths: &OpenFilePaths, target: &Path, symbols: &[SymbolEntry]) -> bool {
    is_open_target(paths, target)
        && symbols.iter().flat_map(|symbol| symbol.references.iter().flatten())
            .any(|location| is_open_reference(paths, target, location))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// A manager whose servers never start: every request fails at once.
    fn failing_manager() -> LspManager {
        LspManager::with_launcher(Arc::new(|_, _| Err("no server".to_string())))
    }

    fn drain(indexer: &mut DependencyIndexer, manager: &mut LspManager) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while indexer.is_waiting() {
            assert!(std::time::Instant::now() < deadline, "indexer never settled");
            for (id, response) in manager.poll() {
                assert!(indexer.receive(manager, id, response).is_none());
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn failures_are_reported_and_unknown_answers_handed_back() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let root = Path::new("/p");
        let files = [
            (Path::new("/p/a.rs"), "fn a() {}\n"),
            (Path::new("/p/b.rs"), "fn b() {}\n"),
            (Path::new("/p/README.md"), "# no server\n"),
        ];
        indexer.rebuild(&mut manager, root, &files);
        assert!(indexer.is_waiting());
        drain(&mut indexer, &mut manager);

        let progress = indexer.progress(&manager);
        assert_eq!(progress.len(), 1, "markdown has no server");
        assert_eq!((progress[0].server, progress[0].files, progress[0].done), (ServerId::Rust, 2, 2));
        assert_eq!(progress[0].error.as_deref(), Some("no server"));
        assert!(indexer.links(&OpenFiles::new(files)).is_empty());

        let foreign = LspResponse::Symbols(Ok(Vec::new()));
        assert_eq!(indexer.receive(&mut manager, 9999, foreign.clone()), Some(foreign));
    }

    #[test]
    fn rebuild_asks_only_about_new_or_changed_files_and_forgets_closed_ones() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let root = Path::new("/p");
        indexer.rebuild(&mut manager, root, &[(Path::new("/p/a.rs"), "1")]);
        drain(&mut indexer, &mut manager);
        assert!(indexer.take_changed());
        assert!(!indexer.take_changed());

        indexer.rebuild(&mut manager, root, &[(Path::new("/p/a.rs"), "1"), (Path::new("/p/b.rs"), "2")]);
        assert_eq!(indexer.in_flight.len() + indexer.queue.len(), 1, "a.rs is cached");
        drain(&mut indexer, &mut manager);

        indexer.rebuild(&mut manager, root, &[(Path::new("/p/b.rs"), "changed")]);
        assert_eq!(indexer.files.len(), 1, "a.rs closed");
        assert_eq!(indexer.in_flight.len() + indexer.queue.len(), 1, "b.rs changed");
        drain(&mut indexer, &mut manager);

        indexer.rebuild(&mut manager, Path::new("/other"), &[]);
        assert!(indexer.files.is_empty(), "another project starts over");
    }

    #[test]
    fn at_most_max_in_flight_requests_per_server() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let names: Vec<String> = (0..10).map(|i| format!("/p/f{i}.rs")).collect();
        let files: Vec<(&Path, &str)> = names.iter().map(|n| (Path::new(n.as_str()), "x")).collect();
        indexer.rebuild(&mut manager, Path::new("/p"), &files);
        assert_eq!(indexer.in_flight.len(), MAX_IN_FLIGHT);
        assert_eq!(indexer.queue.len(), 10 - MAX_IN_FLIGHT);
        drain(&mut indexer, &mut manager);
        assert_eq!(indexer.progress(&manager)[0].done, 10);
    }

    /// Deliver a particular answer without relying on a worker's timing.
    fn answer(indexer: &mut DependencyIndexer, manager: &mut LspManager, job: Job, response: LspResponse) {
        let id = u64::MAX;
        indexer.in_flight.insert(id, job);
        assert!(indexer.receive(manager, id, response).is_none());
    }

    fn function(name: &str) -> LspSymbol {
        use crate::analysis::lsp::{Range, SymbolKind};
        let at = |character| Position { line: 0, character };
        LspSymbol {
            name: name.into(),
            detail: None,
            kind: SymbolKind::Function,
            range: Range { start: at(0), end: at(13) },
            selection_range: Range { start: at(3), end: at(4) },
            children: vec![],
        }
    }

    #[test]
    fn progress_and_references_outside_the_canvas_do_not_dirty_the_graph() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let target = PathBuf::from("/p/a.rs");
        let other = PathBuf::from("/p/b.rs");
        let text = "fn a() {}";
        indexer.rebuild(&mut manager, Path::new("/p"), &[(&target, text), (&other, text)]);
        indexer.take_changed();
        let hash = hash_text(text);
        answer(&mut indexer, &mut manager, Job::Symbols { path: other, hash }, LspResponse::Symbols(Err("no server".into())));
        assert!(!indexer.take_changed(), "a failed symbol request only updates progress");
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        assert!(!indexer.take_changed(), "a declaration alone does not make an edge");

        let location = |path| Location { path, range: Default::default() };
        for result in [Err("failed".into()), Ok(vec![]), Ok(vec![location(target.clone()), location("/p/closed.rs".into())])] {
            answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, LspResponse::References(result));
            assert!(!indexer.take_changed(), "empty, failed, self and closed-file references do not make edges");
        }
        assert!(indexer.files[&target].answered(), "progress still settles");
    }

    #[cfg(unix)]
    #[test]
    fn canonical_references_and_late_source_symbols_dirty_the_graph() {
        use crate::analysis::lsp::Range;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("a.rs");
        let source = root.join("b.rs");
        let alias = root.join("alias.rs");
        let target_text = "fn a() {}";
        let source_text = "fn b() { a(); }";
        std::fs::write(&target, target_text).unwrap();
        std::fs::write(&source, source_text).unwrap();
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let files = [(target.as_path(), target_text), (alias.as_path(), source_text)];
        indexer.rebuild(&mut manager, &root, &files);
        indexer.take_changed();
        let hash = hash_text(target_text);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        indexer.take_changed();
        let at = |character| Position { line: 0, character };
        let references = LspResponse::References(Ok(vec![Location { path: source, range: Range { start: at(9), end: at(10) } }]));
        let reference_job = Job::References { path: target.clone(), hash, index: 0 };
        answer(&mut indexer, &mut manager, reference_job.clone(), references.clone());
        assert!(indexer.take_changed(), "canonical path refers to the open alias");
        assert_eq!(indexer.links(&OpenFiles::new(files))[0].source, alias);
        answer(&mut indexer, &mut manager, reference_job, references);
        assert!(!indexer.take_changed(), "an identical answer does not change the graph");

        let job = Job::Symbols { path: alias.clone(), hash: hash_text(source_text) };
        answer(&mut indexer, &mut manager, job, LspResponse::Symbols(Ok(vec![function("b")])));
        assert!(indexer.take_changed(), "symbols color the existing edge at its source");
        assert_eq!(indexer.links(&OpenFiles::new(files))[0].source_label.as_deref(), Some("fn"));
    }

    /// `a.rs` defines `a`, which `b.rs` calls on its two lines.
    #[cfg(unix)]
    fn indexer_with_two_calls() -> (tempfile::TempDir, DependencyIndexer, LspManager, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (target, source) = (root.join("a.rs"), root.join("b.rs"));
        std::fs::write(&target, TARGET).unwrap();
        std::fs::write(&source, SOURCE).unwrap();
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        indexer.rebuild(&mut manager, &root, &[(target.as_path(), TARGET), (source.as_path(), SOURCE)]);
        let hash = hash_text(TARGET);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, calls(&source, 2));
        assert!(indexer.take_changed());
        (dir, indexer, manager, target, source)
    }

    const TARGET: &str = "fn a() {}";
    const SOURCE: &str = "fn b() { a(); }\nfn c() { a(); }";

    /// The first `lines` calls of `a` in `source`.
    fn calls(source: &Path, lines: usize) -> LspResponse {
        use crate::analysis::lsp::Range;
        let at = |line, character| Position { line, character };
        LspResponse::References(Ok((0..lines)
            .map(|line| Location { path: source.to_path_buf(), range: Range { start: at(line, 9), end: at(line, 10) } })
            .collect()))
    }

    #[cfg(unix)]
    #[test]
    fn asking_again_keeps_the_edges_until_the_new_references_arrive() {
        let (_dir, mut indexer, mut manager, target, source) = indexer_with_two_calls();
        let open = OpenFiles::new([(target.as_path(), TARGET), (source.as_path(), SOURCE)]);
        let links = |indexer: &DependencyIndexer| indexer.links(&open).iter().map(|l| (l.source.clone(), l.usage)).collect::<Vec<_>>();
        let drawn = links(&indexer);
        assert_eq!(drawn.len(), 2);
        let hash = hash_text(TARGET);

        indexer.ask_again(&target);
        assert!(!indexer.take_changed(), "asking again changes nothing on the canvas");
        assert_eq!(links(&indexer), drawn, "the known uses keep drawing");
        assert!(!indexer.files[&target].answered(), "but the file is not done until it is answered again");
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        assert!(!indexer.take_changed(), "the same symbols take over the old uses");
        assert_eq!(links(&indexer), drawn);
        assert!(!indexer.files[&target].answered());
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, calls(&source, 2));
        assert!(!indexer.take_changed(), "the same uses again");
        assert!(indexer.files[&target].answered());

        indexer.ask_again(&target);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, calls(&source, 1));
        assert!(indexer.take_changed(), "one use fewer is a change");
        assert_eq!(links(&indexer).len(), 1);

        indexer.ask_again(&target);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![])));
        assert!(indexer.take_changed(), "a symbol that is gone takes its uses with it");
        assert!(links(&indexer).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn links_worked_out_once_are_the_ones_worked_out_from_scratch() {
        let (_dir, mut indexer, mut manager, target, source) = indexer_with_two_calls();
        let open = OpenFiles::new([(target.as_path(), TARGET), (source.as_path(), SOURCE)]);
        let fresh = |indexer: &DependencyIndexer| {
            indexer.target_links.lock().unwrap().clear();
            indexer.links(&open)
        };
        let first = indexer.links(&open);
        assert_eq!(format!("{:?}", indexer.links(&open)), format!("{first:?}"), "kept");
        assert_eq!(format!("{:?}", fresh(&indexer)), format!("{first:?}"), "the same from scratch");

        let hash = hash_text(TARGET);
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, calls(&source, 1));
        let after = indexer.links(&open);
        assert_eq!(after.len(), 1, "a new answer is worked out again");
        assert_eq!(format!("{:?}", fresh(&indexer)), format!("{after:?}"));
    }

    #[test]
    fn the_queue_counts_what_each_server_has_waiting() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let files: Vec<(PathBuf, String)> = (0..10).map(|i| (PathBuf::from(format!("/p/f{i}.rs")), format!("fn f{i}() {{}}"))).collect();
        let refs: Vec<(&Path, &str)> = files.iter().map(|(path, text)| (path.as_path(), text.as_str())).collect();
        indexer.rebuild(&mut manager, Path::new("/p"), &refs);
        let waiting: usize = indexer.queued.values().sum();
        assert_eq!(waiting, indexer.queue.len());
        assert_eq!(indexer.in_flight.len(), MAX_IN_FLIGHT, "a full server takes no more");
        assert_eq!(indexer.queue.len(), 10 - MAX_IN_FLIGHT);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_answer_keeps_the_references_it_was_asked_to_refresh() {
        let (_dir, mut indexer, mut manager, target, source) = indexer_with_two_calls();
        let open = OpenFiles::new([(target.as_path(), TARGET), (source.as_path(), SOURCE)]);
        let hash = hash_text(TARGET);

        indexer.ask_again(&target);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, LspResponse::References(Err("content modified".into())));
        assert!(!indexer.take_changed(), "a failed references request is no news");
        assert_eq!(indexer.links(&open).len(), 2);
        assert!(indexer.files[&target].answered(), "the file still settles");

        indexer.ask_again(&target);
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Err("server busy".into())));
        assert!(!indexer.take_changed(), "nor is a failed symbols request");
        assert_eq!(indexer.links(&open).len(), 2);
        assert!(indexer.files[&target].answered());
    }

    #[test]
    fn a_server_is_released_once_it_stays_ready_or_has_answered_everything() {
        let t0 = std::time::Instant::now();
        let at = |secs: f64| t0 + std::time::Duration::from_secs_f64(secs);
        let ready = || Some(ServerStatus::Ready);
        let mut since = None;
        assert!(!release_due(Some(ServerStatus::Indexing), &mut since, false, at(0.0)));
        assert!(!release_due(ready(), &mut since, false, at(1.0)), "just turned Ready");
        assert!(!release_due(ready(), &mut since, false, at(3.5)), "2.5 s Ready");
        assert!(!release_due(Some(ServerStatus::Indexing), &mut since, false, at(3.9)), "busy again");
        assert_eq!(since, None, "the count starts over");
        assert!(!release_due(ready(), &mut since, false, at(4.0)));
        assert!(release_due(ready(), &mut since, false, at(7.0)), "3 s Ready without a break");
        let mut since = None;
        assert!(release_due(ready(), &mut since, true, at(0.0)), "a finished pass needs no wait");
        assert!(!release_due(Some(ServerStatus::Starting), &mut since, true, at(0.0)));
    }

    #[test]
    fn a_pass_is_finished_when_the_server_is_ready_and_every_file_is_answered() {
        let entry = |symbols: Option<Result<Vec<SymbolEntry>, String>>, stale, retried| FileEntry {
            hash: 0, server: ServerId::Rust, language_id: "rust", text: String::new(), symbols, stale, retried,
        };
        let answered = || entry(Some(Ok(vec![])), false, false);
        let ready = Some(ServerStatus::Ready);
        assert!(finished_pass(ready.clone(), [answered(), answered()].iter(), false));
        assert!(!finished_pass(Some(ServerStatus::Indexing), [answered()].iter(), false), "still indexing");
        assert!(!finished_pass(ready.clone(), [answered()].iter(), true), "a request on its way");
        assert!(!finished_pass(ready.clone(), [answered(), entry(None, false, false)].iter(), false), "a file not answered");
        assert!(!finished_pass(ready.clone(), [entry(Some(Ok(vec![])), true, false)].iter(), false), "an answer to ask again");
        assert!(finished_pass(ready, [entry(Some(Ok(vec![])), true, true)].iter(), false), "asked again already");
    }

    #[cfg(unix)]
    #[test]
    fn language_server_edges_wait_until_their_server_is_released() {
        let (_dir, mut indexer, manager, target, source) = indexer_with_two_calls();
        let open = OpenFiles::new([(target.as_path(), TARGET), (source.as_path(), SOURCE)]);
        assert_eq!(indexer.links(&open).len(), 2, "not held: the edges show as they come");

        indexer.set_hold_until_ready(true);
        assert!(indexer.take_changed(), "holding takes the edges off");
        assert!(indexer.links(&open).is_empty(), "the server is not released");
        assert!(indexer.progress(&manager).iter().all(|p| p.held));
        indexer.set_hold_until_ready(true);
        assert!(!indexer.take_changed(), "the same setting again changes nothing");

        indexer.ready.insert(ServerId::Rust);
        assert_eq!(indexer.links(&open).len(), 2, "a finished server's edges show");
        indexer.ask_again(&target);
        assert_eq!(indexer.links(&open).len(), 2, "and are not held again");

        indexer.ready.clear();
        indexer.set_hold_until_ready(false);
        assert!(indexer.take_changed(), "letting go brings them back");
        assert_eq!(indexer.links(&open).len(), 2);
    }

    #[test]
    fn occurrence_picking_uses_exact_utf16_reference_ranges_even_for_an_alias() {
        use crate::analysis::lsp::{Range, SymbolKind};
        let range = |start, end| Range {
            start: Position { line: 0, character: start },
            end: Position { line: 0, character: end },
        };
        let symbol = LspSymbol {
            name: "greet".into(), detail: None, kind: SymbolKind::Function,
            range: range(0, 26), selection_range: range(16, 21), children: vec![],
        };
        let definition = PathBuf::from("/p/definition.ts");
        let source = PathBuf::from("/p/use.ts");
        let source_text = "\"😀\"; saluer(); // saluer is an alias";
        let file = |text: &str, symbols| FileEntry {
            hash: hash_text(text), server: ServerId::TypeScript, language_id: "typescript",
            text: text.into(), symbols: Some(Ok(symbols)), stale: false, retried: false,
        };
        let mut indexer = DependencyIndexer::default();
        indexer.files.insert(definition.clone(), file("export function greet() {}", vec![SymbolEntry {
            symbol: symbol.clone(), label: "fn".into(), definition: LineSpan { start: 0, end: 0 },
            position: symbol.selection_range.start, name_end: symbol.selection_range.end,
            references: Some(vec![
                Location { path: source.clone(), range: range(6, 12) },
                Location { path: definition.clone(), range: range(16, 21) },
            ]),
            outdated: false,
            revision: 0,
        }]));
        indexer.files.insert(source.clone(), file(source_text, vec![]));
        let occurrences = indexer.symbol_occurrences(&source, 0);
        assert_eq!(occurrences.len(), 1, "the spelling in the comment is not an LSP occurrence");
        let occurrence = &occurrences[0];
        assert_eq!(occurrence.symbol.name, "greet");
        let (_, start, end) = occurrence.name_span;
        assert_eq!(&source_text[start..end], "saluer", "UTF-16 is converted after the emoji");
        assert_eq!(occurrence.definition_path, definition);
        assert_eq!(indexer.symbol_occurrences(&definition, 0).len(), 1, "declaration reference is deduplicated");
        assert!(indexer.symbol_occurrences(&source, 1).is_empty());
        let open = OpenFiles::new(indexer.files.iter().map(|(path, entry)| (path.as_path(), entry.text.as_str())));
        let links = indexer.links(&open);
        let (_, start, end) = links[0].source_name_span.unwrap();
        assert_eq!(&source_text[start..end], "saluer", "edge carries the exact UTF-16 alias reference range");
    }

    #[test]
    fn a_use_in_a_closed_file_makes_no_edge_and_is_a_link_for_whoever_reads_past_the_open_files() {
        let mut manager = failing_manager();
        let mut indexer = DependencyIndexer::default();
        let (target, caller, lib) = (PathBuf::from("/p/a.rs"), PathBuf::from("/p/closed.rs"), PathBuf::from("/p/lib.rs"));
        let (target_text, caller_text, lib_text) = ("fn a() {}", "fn c() {\n    a();\n}\n", "fn l() {}");
        indexer.rebuild(&mut manager, Path::new("/p"), &[(&target, target_text)]);
        let hash = hash_text(target_text);
        let before = indexer.answers();
        answer(&mut indexer, &mut manager, Job::Symbols { path: target.clone(), hash }, LspResponse::Symbols(Ok(vec![function("a")])));
        let at = |line, character| Position { line, character };
        let call = Location { path: caller.clone(), range: crate::analysis::lsp::Range { start: at(1, 4), end: at(1, 5) } };
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, LspResponse::References(Ok(vec![call])));
        assert!(indexer.answers() > before, "an answer that tells of a use counts, though it changes no edge");
        let told = indexer.answers();
        indexer.queue.clear();
        indexer.queued.clear();
        let again = Location { path: caller.clone(), range: crate::analysis::lsp::Range { start: at(1, 4), end: at(1, 5) } };
        answer(&mut indexer, &mut manager, Job::References { path: target.clone(), hash, index: 0 }, LspResponse::References(Ok(vec![again])));
        assert_eq!(indexer.answers(), told, "the same answer again tells nothing new");
        let open = OpenFiles::new([(target.as_path(), target_text)]);
        assert!(indexer.links(&open).is_empty(), "closed.rs is not on the canvas");

        let uses = indexer.uses_beyond_open();
        assert_eq!(uses.len(), 1);
        let all = OpenFiles::new([(target.as_path(), target_text), (caller.as_path(), caller_text)]);
        let is_open = |path: &Path| path == target;
        let links = links_beyond(&uses, &all, &is_open, &Default::default());
        assert_eq!(links.len(), 1);
        assert_eq!((links[0].source.as_path(), links[0].target.as_path()), (caller.as_path(), target.as_path()));
        assert_eq!(links[0].usage, LineSpan { start: 1, end: 1 });
        assert_eq!(links[0].source_name_span, Some((1, 4, 5)));

        // A file read without being open is asked about, kept through a
        // rebuild, and forgotten when it is no longer wanted.
        indexer.set_reach(&mut manager, &[(lib.clone(), Arc::from(lib_text))]);
        assert!(indexer.files.contains_key(&lib));
        indexer.rebuild(&mut manager, Path::new("/p"), &[(&target, target_text)]);
        assert!(indexer.files.contains_key(&lib), "a rebuild keeps what the tray reads");
        assert!(indexer.links(&open).is_empty());
        indexer.set_reach(&mut manager, &[]);
        assert!(!indexer.files.contains_key(&lib) && indexer.files.contains_key(&target));
    }

    #[test]
    fn a_link_to_a_closed_file_is_kept_but_drawn_only_once_it_is_open() {
        let root = Path::new("/p");
        let folder = vec![PathBuf::from("/p/web/a.ts")];
        let mut indexer = DependencyIndexer::default();
        indexer.set_workspace_index(std::sync::Arc::new(crate::analysis::dependencies::WorkspaceIndex::new(&folder)));
        let app = (Path::new("/p/web/app.ts"), "import { a } from './a';\n");
        let a = (Path::new("/p/web/a.ts"), "export const a = 1;\n");

        indexer.refresh_local_snapshot(root, &[app]);
        assert_eq!(indexer.local.links.len(), 1, "the import resolves to the folder's a.ts");
        assert!(indexer.links(&OpenFiles::new([app])).is_empty(), "but a.ts is not on the canvas");

        indexer.refresh_local_snapshot(root, &[app, a]);
        let links = indexer.links(&OpenFiles::new([app, a]));
        assert_eq!((links.len(), links[0].target.as_path()), (1, a.0));
    }

    #[test]
    fn the_first_rebuild_of_a_project_keeps_the_folders_files_it_was_given() {
        let root = Path::new("/p");
        let folder = vec![PathBuf::from("/p/web/a.ts")];
        let mut indexer = DependencyIndexer::default();
        indexer.set_workspace_index(Arc::new(crate::analysis::dependencies::WorkspaceIndex::new(&folder)));
        let mut manager = failing_manager();
        let app = (Path::new("/p/web/app.ts"), "import { a } from './a';\n");
        // The root is new here, which resets the indexer.
        indexer.rebuild(&mut manager, root, &[app]);
        assert_eq!(indexer.local.links.len(), 1, "the import still resolves to the folder's a.ts");
    }
}
