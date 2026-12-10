//! Non-blocking front end to the language servers, owned by the UI.
//!
//! Each `(server, workspace root)` gets one worker thread, started on the
//! first request. The worker owns an [`LspClient`] and runs requests one at a
//! time; results come back through [`LspManager::poll`], and the worker asks
//! egui for a repaint when one is ready. The UI thread never waits on a server.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::client::{Connection, LspClient, ProgressTokens, StderrTail};
use super::{Location, LspSymbol, Position, ServerId};

/// How long one request may take. rust-analyzer can block a first request
/// until it has loaded the workspace.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a worker waits before each start of a server that exited; one
/// try per entry, then the server stays `Failed` until restarted by hand.
const RESTART_DELAYS: [Duration; 3] = if cfg!(test) {
    [Duration::from_millis(10); 3]
} else {
    [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(15)]
};

pub type RequestId = u64;

/// Starts a server for a workspace root and returns its pipes.
pub type Launcher = Arc<dyn Fn(ServerId, &Path) -> Result<Connection, String> + Send + Sync>;

#[derive(Debug, Clone)]
pub enum LspRequest {
    Symbols {
        path: PathBuf,
        language_id: &'static str,
        text: String,
    },
    References {
        path: PathBuf,
        language_id: &'static str,
        text: String,
        position: Position,
    },
    /// Everything about the symbol at `position` (see [`super::graph`]).
    SymbolGraph {
        path: PathBuf,
        language_id: &'static str,
        text: String,
        position: Position,
    },
    /// The files that define what is at each of `positions`.
    Definitions {
        path: PathBuf,
        language_id: &'static str,
        text: String,
        positions: Vec<Position>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum LspResponse {
    Symbols(Result<Vec<LspSymbol>, String>),
    References(Result<Vec<Location>, String>),
    SymbolGraph(Result<super::graph::SymbolGraph, String>),
    Definitions(Result<Vec<PathBuf>, String>),
}

impl LspResponse {
    /// Why the server could not answer, if it could not.
    pub fn error(&self) -> Option<&str> {
        match self {
            LspResponse::Symbols(Err(e))
            | LspResponse::References(Err(e))
            | LspResponse::SymbolGraph(Err(e))
            | LspResponse::Definitions(Err(e)) => Some(e),
            _ => None,
        }
    }
}

impl LspRequest {
    /// The name of the request, for the log.
    pub fn kind(&self) -> &'static str {
        match self {
            LspRequest::Symbols { .. } => "symbols",
            LspRequest::References { .. } => "references",
            LspRequest::SymbolGraph { .. } => "symbol graph",
            LspRequest::Definitions { .. } => "definitions",
        }
    }

    /// The file the request is about.
    pub fn path(&self) -> &Path {
        match self {
            LspRequest::Symbols { path, .. }
            | LspRequest::References { path, .. }
            | LspRequest::SymbolGraph { path, .. }
            | LspRequest::Definitions { path, .. } => path,
        }
    }
}

/// A request slower than this is logged (at debug) even when it is answered.
const SLOW_REQUEST: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerStatus {
    Starting,
    /// Running and reporting work in progress (usually indexing).
    Indexing,
    Ready,
    Failed(String),
}

struct Job {
    id: RequestId,
    request: LspRequest,
    ctx: Option<egui::Context>,
}

#[derive(Default)]
struct Shared {
    failed: Option<String>,
    progress: Option<ProgressTokens>,
}

struct ServerHandle {
    jobs: Sender<Job>,
    shared: Arc<Mutex<Shared>>,
}

pub struct LspManager {
    launcher: Launcher,
    servers: HashMap<(ServerId, PathBuf), ServerHandle>,
    next_id: RequestId,
    results_tx: Sender<(RequestId, LspResponse)>,
    results_rx: Receiver<(RequestId, LspResponse)>,
}

impl Default for LspManager {
    fn default() -> Self {
        Self::with_launcher(Arc::new(spawn_server))
    }
}

impl LspManager {
    pub fn with_launcher(launcher: Launcher) -> Self {
        let (results_tx, results_rx) = mpsc::channel();
        Self {
            launcher,
            servers: HashMap::new(),
            next_id: 0,
            results_tx,
            results_rx,
        }
    }

    /// Stops the running servers; the next request starts them again (after
    /// an answer about a suggested command, say).
    pub fn restart_servers(&mut self) {
        self.servers.clear();
    }

    /// Replaces how servers are started, and stops the running ones.
    pub fn set_launcher(&mut self, launcher: Launcher) {
        self.launcher = launcher;
        self.servers.clear();
    }

    /// Queues `request` on the server for `root`, starting it if needed.
    /// `ctx` gets a repaint request when the answer is ready.
    pub fn request(
        &mut self,
        ctx: Option<&egui::Context>,
        server: ServerId,
        root: &Path,
        request: LspRequest,
    ) -> RequestId {
        self.next_id += 1;
        let id = self.next_id;
        let job = Job {
            id,
            request,
            ctx: ctx.cloned(),
        };
        let key = (server, root.to_path_buf());
        let (launcher, results) = (self.launcher.clone(), self.results_tx.clone());
        let handle = self
            .servers
            .entry(key)
            .or_insert_with(|| start_worker(launcher, server, root, results));
        if let Err(mpsc::SendError(job)) = handle.jobs.send(job) {
            // The worker is gone (it panicked); report instead of hanging.
            let _ = self.results_tx.send((id, failure(&job.request, "The language server worker stopped.".into())));
        }
        id
    }

    /// Answers that arrived since the last call.
    pub fn poll(&mut self) -> Vec<(RequestId, LspResponse)> {
        self.results_rx.try_iter().collect()
    }

    /// The activity line for servers that are not ready yet ("TypeScript
    /// language server loading…"), if any is starting or indexing for `root`.
    pub fn loading_message(&self, root: &Path) -> Option<String> {
        let statuses: Vec<(ServerId, Option<ServerStatus>, Option<String>)> =
            ServerId::ALL.iter().map(|&s| (s, self.status(s, root), self.activity(s, root))).collect();
        loading_text(&statuses)
    }

    /// What the server for `root` says it is doing while it is busy: the
    /// title and message of its work-done progress ("Building build scripts
    /// · 12/140"), or rust-analyzer's `serverStatus` message (TASK-149).
    pub fn activity(&self, server: ServerId, root: &Path) -> Option<String> {
        let handle = self.servers.get(&(server, root.to_path_buf()))?;
        let shared = handle.shared.lock().unwrap();
        let tokens = shared.progress.as_ref()?;
        tokens.lock().unwrap().doing()
    }

    /// State of the server for `root`; `None` if it was never asked anything.
    pub fn status(&self, server: ServerId, root: &Path) -> Option<ServerStatus> {
        let handle = self.servers.get(&(server, root.to_path_buf()))?;
        let shared = handle.shared.lock().unwrap();
        Some(if let Some(err) = &shared.failed {
            ServerStatus::Failed(err.clone())
        } else {
            match &shared.progress {
                None => ServerStatus::Starting,
                Some(tokens) if !tokens.lock().unwrap().is_empty() => ServerStatus::Indexing,
                Some(_) => ServerStatus::Ready,
            }
        })
    }
}

fn failure(request: &LspRequest, err: String) -> LspResponse {
    match request {
        LspRequest::Symbols { .. } => LspResponse::Symbols(Err(err)),
        LspRequest::References { .. } => LspResponse::References(Err(err)),
        LspRequest::SymbolGraph { .. } => LspResponse::SymbolGraph(Err(err)),
        LspRequest::Definitions { .. } => LspResponse::Definitions(Err(err)),
    }
}

fn start_worker(
    launcher: Launcher,
    server: ServerId,
    root: &Path,
    results: Sender<(RequestId, LspResponse)>,
) -> ServerHandle {
    let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let worker_shared = shared.clone();
    let root = root.to_path_buf();
    // The worker logs where its creator does (a test's capture, say).
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    let spawned = thread::Builder::new()
        .name(format!("lsp-{}", server.name().to_lowercase()))
        .spawn(move || {
            let reply = |job: &Job, response: LspResponse| {
                let _ = results.send((job.id, response));
                if let Some(ctx) = &job.ctx {
                    ctx.request_repaint();
                }
            };
            let _log = tracing::dispatcher::set_default(&dispatch);
            let _server = tracing::info_span!("language server", server = server.name(), root = %root.display()).entered();
            let connect = || {
                launcher(server, &root).and_then(|conn| {
                    LspClient::start_with(conn, &root, REQUEST_TIMEOUT, &server.settings(&root)).map_err(|e| e.to_string())
                })
            };
            let start = std::time::Instant::now();
            let mut client = match connect() {
                Ok(client) => {
                    tracing::info!(ms = crate::telemetry::ms(start.elapsed()), "language server started");
                    worker_shared.lock().unwrap().progress = Some(client.progress());
                    Some(client)
                }
                Err(err) => {
                    tracing::warn!(server = server.name(), error = %err, "language server failed");
                    worker_shared.lock().unwrap().failed = Some(err);
                    None
                }
            };
            let (mut answered, mut failed, mut refused, mut restarts) = (0u64, 0u64, 0u64, 0usize);
            for job in jobs_rx {
                let Some(running) = client.as_mut() else {
                    // No server: fail at once, without a line per request.
                    refused += 1;
                    let err = worker_shared.lock().unwrap().failed.clone().unwrap_or_default();
                    reply(&job, failure(&job.request, err));
                    continue;
                };
                let asked = std::time::Instant::now();
                let response = run(running, &job.request);
                let took = asked.elapsed();
                answered += 1;
                let error = response.error();
                failed += u64::from(error.is_some());
                if error.is_some() || took >= SLOW_REQUEST {
                    tracing::debug!(
                        request = job.request.kind(),
                        path = %job.request.path().display(),
                        ms = crate::telemetry::ms(took),
                        error,
                        "language server request"
                    );
                }
                if !running.is_closed() {
                    reply(&job, response);
                    continue;
                }
                // The server exited (tsserver out of memory, say). Starting
                // before the reply: the indexer asks this file again once the
                // new server is ready.
                let why = error.map(str::to_owned).unwrap_or_else(|| "The language server exited.".to_owned());
                tracing::warn!(server = server.name(), restarts, error = %why, "language server exited");
                worker_shared.lock().unwrap().progress = None;
                reply(&job, response);
                drop(client.take()); // reaps the dead process
                client = restart(&connect, &worker_shared, &mut restarts, why);
            }
            tracing::info!(answered, failed, refused, restarts, "language server stopped");
            // The manager is gone: dropping the client shuts the server down.
        });
    if let Err(e) = spawned {
        tracing::error!(server = server.name(), error = %e, "no thread for the language server");
        shared.lock().unwrap().failed = Some(format!("Could not start a worker thread: {e}"));
    }
    ServerHandle {
        jobs: jobs_tx,
        shared,
    }
}

/// Starts the server of a worker again after it exited, waiting
/// [`RESTART_DELAYS`] before each try. When the tries are used up the server
/// is `Failed` with `why` (the last exit or start error), and `None` makes
/// the worker fail every later request at once.
fn restart(
    connect: &dyn Fn() -> Result<LspClient, String>,
    shared: &Mutex<Shared>,
    restarts: &mut usize,
    mut why: String,
) -> Option<LspClient> {
    while let Some(&delay) = RESTART_DELAYS.get(*restarts) {
        thread::sleep(delay);
        *restarts += 1;
        let start = std::time::Instant::now();
        match connect() {
            Ok(client) => {
                tracing::info!(restarts = *restarts, ms = crate::telemetry::ms(start.elapsed()), "language server restarted");
                shared.lock().unwrap().progress = Some(client.progress());
                return Some(client);
            }
            Err(err) => {
                tracing::warn!(restarts = *restarts, error = %err, "language server failed to restart");
                why = err;
            }
        }
    }
    tracing::warn!(restarts = *restarts, "language server gave up: it keeps exiting");
    shared.lock().unwrap().failed = Some(format!(
        "It exited {} times; restart it from the LSP panel. {why}",
        *restarts + 1
    ));
    None
}

fn run(client: &mut LspClient, request: &LspRequest) -> LspResponse {
    match request {
        LspRequest::Symbols {
            path,
            language_id,
            text,
        } => LspResponse::Symbols(
            client
                .sync_document(path, language_id, text)
                .and_then(|_| client.document_symbols(path))
                .map_err(|e| e.to_string()),
        ),
        LspRequest::References {
            path,
            language_id,
            text,
            position,
        } => LspResponse::References(
            client
                .sync_document(path, language_id, text)
                .and_then(|_| client.references(path, *position))
                .map_err(|e| e.to_string()),
        ),
        LspRequest::SymbolGraph {
            path,
            language_id,
            text,
            position,
        } => LspResponse::SymbolGraph(
            client
                .sync_document(path, language_id, text)
                .and_then(|_| client.symbol_graph(path, *position))
                .map_err(|e| e.to_string()),
        ),
        LspRequest::Definitions {
            path,
            language_id,
            text,
            positions,
        } => LspResponse::Definitions(
            client
                .sync_document(path, language_id, text)
                .and_then(|_| client.definition_files(path, positions))
                .map_err(|e| e.to_string()),
        ),
    }
}

/// The command that starts `server` for the workspace `root`: a user
/// override (`SPATIALCODING_LSP_*`) wins; then a command the repository
/// suggests in `.codecanvas/settings.json` and the user allowed (an
/// unanswered suggestion is queued for the dialog); then the defaults.
pub fn server_command(server: ServerId, root: &Path) -> Result<Vec<String>, String> {
    server_command_in(server, root, None)
}

/// [`server_command`] looking the defaults up in `path`, the project's `PATH`
/// (see [`super::environment`]).
pub fn server_command_in(server: ServerId, root: &Path, path: Option<&str>) -> Result<Vec<String>, String> {
    let suggested = if std::env::var_os(server.env_var()).is_some() {
        None
    } else {
        super::project_config::command_for(server, root)
    };
    match suggested {
        Some(cmd) => Ok(cmd),
        None => server.command_in(path),
    }
}

/// The default [`Launcher`]: runs [`ServerId::command`] in `root` with piped
/// stdio.
pub fn spawn_server(server: ServerId, root: &Path) -> Result<Connection, String> {
    // The project's environment (login shell, direnv): the first server of a
    // folder waits for it here, on its own worker thread, and the rest share it.
    let project_env = super::environment::env_for(root);
    let path = project_env.as_ref().and_then(|env| env.path());
    let cmd = server_command_in(server, root, path)?;
    let program = super::environment::which_in(&cmd[0], path).unwrap_or_else(|| PathBuf::from(&cmd[0]));
    let mut command = Command::new(program);
    if let Some(env) = &project_env {
        env.apply(&mut command);
    }
    let mut child = command
        .args(&cmd[1..])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            format!(
                "Could not start `{}`: {e}. Set {} to the server command.",
                cmd.join(" "),
                server.env_var()
            )
        })?;
    let stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().map(StderrTail::capture);
    Ok(Connection {
        reader: Box::new(stdout),
        writer: Box::new(stdin),
        child: Some(child),
        stderr,
    })
}

/// "TypeScript language server loading…" (or "indexing…") for the servers in
/// `statuses` that are not ready, joined when several are.
pub fn loading_text(statuses: &[(ServerId, Option<ServerStatus>, Option<String>)]) -> Option<String> {
    let parts: Vec<String> = statuses
        .iter()
        .filter_map(|(server, status, doing)| match status {
            Some(ServerStatus::Starting) => Some(format!("{} language server loading", server.name())),
            Some(ServerStatus::Indexing) => Some(match doing {
                Some(doing) => format!("{} language server: {doing}", server.name()),
                None => format!("{} language server indexing", server.name()),
            }),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| format!("{}\u{2026}", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_loading_line_names_the_servers_that_are_not_ready() {
        use super::{loading_text, ServerId::*, ServerStatus::*};
        assert_eq!(loading_text(&[]), None);
        assert_eq!(loading_text(&[(Rust, Some(Ready), None), (Go, None, None)]), None, "ready or never started: nothing");
        assert_eq!(loading_text(&[(TypeScript, Some(Starting), None)]).as_deref(), Some("TypeScript language server loading\u{2026}"));
        assert_eq!(loading_text(&[(Rust, Some(Indexing), None)]).as_deref(), Some("Rust language server indexing\u{2026}"));
        assert_eq!(
            loading_text(&[(Rust, Some(Indexing), None), (Python, Some(Failed("x".into())), None), (Go, Some(Starting), None)]).as_deref(),
            Some("Rust language server indexing, Go language server loading\u{2026}"),
            "a failed server is not loading"
        );
        assert_eq!(
            loading_text(&[(Rust, Some(Indexing), Some("Building build scripts \u{b7} 12/140".into()))]).as_deref(),
            Some("Rust language server: Building build scripts \u{b7} 12/140\u{2026}"),
            "what the server says it does"
        );
    }

    use super::*;
    use crate::analysis::lsp::protocol::{read_message, write_message};
    use serde_json::json;
    use std::io::BufReader;
    use std::time::Instant;

    /// A launcher whose servers answer `initialize`, return one symbol named
    /// after the file, and count how often they were started.
    fn counting_launcher(starts: Arc<Mutex<usize>>) -> Launcher {
        exiting_launcher(starts, |_, _| false)
    }

    /// Like [`counting_launcher`], but the `n`th server started (from 1)
    /// exits, closing its pipes, when it gets a request `exits(n, method)`
    /// says it dies on.
    fn exiting_launcher(starts: Arc<Mutex<usize>>, exits: impl Fn(usize, &str) -> bool + Send + Sync + Copy + 'static) -> Launcher {
        Arc::new(move |_server, _root| {
            let n = {
                let mut starts = starts.lock().unwrap();
                *starts += 1;
                *starts
            };
            let (client_reader, mut w) = std::io::pipe().unwrap();
            let (server_reader, client_writer) = std::io::pipe().unwrap();
            thread::spawn(move || {
                let mut r = BufReader::new(server_reader);
                while let Ok(Some(msg)) = read_message(&mut r) {
                    if msg.get("id").is_some() && exits(n, msg["method"].as_str().unwrap_or_default()) {
                        return; // drops both pipe ends: the process "exits"
                    }
                    let result = match msg["method"].as_str() {
                        Some("textDocument/documentSymbol") => {
                            let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap();
                            let name = uri.rsplit('/').next().unwrap();
                            let r = json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}});
                            json!([{"name": name, "kind": 12, "range": r, "selectionRange": r}])
                        }
                        Some(_) if msg.get("id").is_some() => json!(null),
                        _ => continue,
                    };
                    write_message(&mut w, &json!({"jsonrpc": "2.0", "id": msg["id"], "result": result})).unwrap();
                }
            });
            Ok(Connection {
                reader: Box::new(client_reader),
                writer: Box::new(client_writer),
                child: None,
                stderr: None,
            })
        })
    }

    fn wait_for(manager: &mut LspManager, n: usize) -> Vec<(RequestId, LspResponse)> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut out = Vec::new();
        while out.len() < n && Instant::now() < deadline {
            out.extend(manager.poll());
            thread::sleep(Duration::from_millis(5));
        }
        out
    }

    fn symbols(path: &str) -> LspRequest {
        LspRequest::Symbols {
            path: PathBuf::from(path),
            language_id: "rust",
            text: String::new(),
        }
    }

    #[test]
    fn requests_run_in_the_background_on_one_server_per_root() {
        let starts = Arc::new(Mutex::new(0));
        let mut manager = LspManager::with_launcher(counting_launcher(starts.clone()));
        let root = Path::new("/proj");
        assert_eq!(manager.status(ServerId::Rust, root), None);

        let a = manager.request(None, ServerId::Rust, root, symbols("/proj/a.rs"));
        let b = manager.request(None, ServerId::Rust, root, symbols("/proj/b.rs"));
        let mut results = wait_for(&mut manager, 2);
        results.sort_by_key(|(id, _)| *id);
        let names: Vec<(RequestId, String)> = results
            .into_iter()
            .map(|(id, r)| match r {
                LspResponse::Symbols(Ok(s)) => (id, s[0].name.clone()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(names, [(a, "a.rs".into()), (b, "b.rs".into())]);
        assert_eq!(*starts.lock().unwrap(), 1, "one server for both requests");
        assert_eq!(manager.status(ServerId::Rust, root), Some(ServerStatus::Ready));

        manager.request(None, ServerId::Rust, Path::new("/other"), symbols("/other/c.rs"));
        manager.request(None, ServerId::Go, root, symbols("/proj/d.go"));
        wait_for(&mut manager, 2);
        assert_eq!(*starts.lock().unwrap(), 3, "a new server per root and per language");
    }

    #[test]
    fn a_server_that_fails_to_start_fails_every_request() {
        let launcher: Launcher = Arc::new(|server, _| Err(format!("no server, set {}", server.env_var())));
        let mut manager = LspManager::with_launcher(launcher);
        let root = Path::new("/proj");
        manager.request(None, ServerId::Rust, root, symbols("/proj/a.rs"));
        manager.request(
            None,
            ServerId::Rust,
            root,
            LspRequest::References {
                path: "/proj/a.rs".into(),
                language_id: "rust",
                text: String::new(),
                position: Position::default(),
            },
        );
        let results = wait_for(&mut manager, 2);
        let err = "no server, set SPATIALCODING_LSP_RUST".to_string();
        assert_eq!(results[0].1, LspResponse::Symbols(Err(err.clone())));
        assert_eq!(results[1].1, LspResponse::References(Err(err.clone())));
        assert_eq!(manager.status(ServerId::Rust, root), Some(ServerStatus::Failed(err)));
    }

    fn references(path: &str) -> LspRequest {
        LspRequest::References {
            path: PathBuf::from(path),
            language_id: "rust",
            text: String::new(),
            position: Position::default(),
        }
    }

    /// Waits until `status` of the Rust server for `root` says `done`.
    fn wait_status(manager: &LspManager, root: &Path, done: impl Fn(&Option<ServerStatus>) -> bool) -> Option<ServerStatus> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let status = manager.status(ServerId::Rust, root);
            if done(&status) || Instant::now() > deadline {
                return status;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    // TASK-145: tsserver aborted mid-session and the worker kept the dead
    // client, failing ~15,000 queued requests one by one for 20 minutes.
    #[test]
    fn a_server_that_exits_is_started_again() {
        let starts = Arc::new(Mutex::new(0));
        // The first server dies on the first references request.
        let launcher = exiting_launcher(starts.clone(), |n, method| n == 1 && method == "textDocument/references");
        let mut manager = LspManager::with_launcher(launcher);
        let root = Path::new("/proj");
        let (results, log) = crate::telemetry::capture(|| {
            manager.request(None, ServerId::Rust, root, references("/proj/a.rs"));
            let mut results = wait_for(&mut manager, 1);
            manager.request(None, ServerId::Rust, root, symbols("/proj/b.rs"));
            results.extend(wait_for(&mut manager, 1));
            results
        });
        assert!(
            matches!(&results[0].1, LspResponse::References(Err(e)) if e.contains("exited")),
            "{:?}",
            results[0].1
        );
        assert!(
            matches!(&results[1].1, LspResponse::Symbols(Ok(s)) if s[0].name == "b.rs"),
            "the next request is answered by a new server: {:?}",
            results[1].1
        );
        assert_eq!(*starts.lock().unwrap(), 2);
        assert_eq!(wait_status(&manager, root, |s| *s == Some(ServerStatus::Ready)), Some(ServerStatus::Ready));
        let warnings: Vec<&str> = log.lines().filter(|l| l.contains(r#""level":"WARN""#)).collect();
        assert_eq!(warnings.len(), 1, "one warning per exit: {warnings:#?}");
        assert!(warnings[0].contains("language server exited"), "{}", warnings[0]);
        assert!(log.contains("language server restarted"), "{log}");
    }

    #[test]
    fn the_server_reads_starting_while_it_is_started_again() {
        // A worker answers the request that saw the exit only after it
        // marked the server Starting: the indexer asks that file again
        // once the new server is Ready (FileEntry::stale).
        let starts = Arc::new(Mutex::new(0));
        let inner = exiting_launcher(starts.clone(), |n, method| n == 1 && method == "textDocument/references");
        // The second start waits for the test to let it go.
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let counted = starts.clone();
        let launcher: Launcher = Arc::new(move |server, root| {
            if *counted.lock().unwrap() == 1 {
                let _ = gate.lock().unwrap().recv();
            }
            inner(server, root)
        });
        let mut manager = LspManager::with_launcher(launcher);
        let root = Path::new("/proj");
        manager.request(None, ServerId::Rust, root, symbols("/proj/a.rs"));
        wait_for(&mut manager, 1);
        assert_eq!(manager.status(ServerId::Rust, root), Some(ServerStatus::Ready));
        manager.request(None, ServerId::Rust, root, references("/proj/a.rs"));
        assert!(wait_for(&mut manager, 1)[0].1.error().is_some());
        assert_eq!(manager.status(ServerId::Rust, root), Some(ServerStatus::Starting), "when the failure arrives");
        go.send(()).unwrap();
        assert_eq!(wait_status(&manager, root, |s| *s == Some(ServerStatus::Ready)), Some(ServerStatus::Ready));
    }

    #[test]
    fn a_server_that_keeps_exiting_fails_fast_after_the_last_restart() {
        let starts = Arc::new(Mutex::new(0));
        let launcher = exiting_launcher(starts.clone(), |_, method| method == "textDocument/references");
        let mut manager = LspManager::with_launcher(launcher);
        let root = Path::new("/proj");
        let (status, log) = crate::telemetry::capture(|| {
            for _ in 0..=RESTART_DELAYS.len() {
                manager.request(None, ServerId::Rust, root, references("/proj/a.rs"));
                wait_for(&mut manager, 1);
            }
            wait_status(&manager, root, |s| matches!(s, Some(ServerStatus::Failed(_))))
        });
        assert_eq!(*starts.lock().unwrap(), 1 + RESTART_DELAYS.len(), "started, then restarted each time");
        let Some(ServerStatus::Failed(err)) = status else { panic!("{status:?}") };
        assert!(err.contains("restart it from the LSP panel"), "{err}");
        assert!(log.contains("language server gave up"), "{log}");

        // Later requests fail at once, with no line each.
        let (results, log) = crate::telemetry::capture(|| {
            let started = Instant::now();
            for _ in 0..100 {
                manager.request(None, ServerId::Rust, root, symbols("/proj/a.rs"));
            }
            let results = wait_for(&mut manager, 100);
            assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
            results
        });
        assert_eq!(results.len(), 100);
        assert!(results.iter().all(|(_, r)| r.error() == Some(err.as_str())));
        assert!(!log.contains("language server request"), "{log}");
        assert_eq!(*starts.lock().unwrap(), 1 + RESTART_DELAYS.len(), "not started again");

        // Restarting by hand starts it again.
        manager.restart_servers();
        manager.request(None, ServerId::Rust, root, symbols("/proj/a.rs"));
        assert!(matches!(wait_for(&mut manager, 1)[0].1, LspResponse::Symbols(Ok(_))), "a new server answers");
        assert_eq!(*starts.lock().unwrap(), 2 + RESTART_DELAYS.len());
    }

    /// Kills a real typescript-language-server (and its tsserver) mid-session:
    /// `cargo test --lib -- --ignored real_typescript_server`.
    #[test]
    #[ignore = "needs the typescript server installed by the app and takes a few seconds"]
    fn real_typescript_server_killed_mid_session_is_started_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let file = root.join("a.ts");
        let text = "export function hello() {}\nhello();\n";
        std::fs::write(&file, text).unwrap();
        std::fs::write(root.join("tsconfig.json"), "{}").unwrap();
        // The managed server, without the login shell's environment.
        let launcher: Launcher = Arc::new(|server, root| {
            let cmd = super::super::install::managed_command(server, &super::super::install::install_dir())
                .ok_or("typescript server not installed")?;
            let mut child = Command::new(&cmd[0])
                .args(&cmd[1..])
                .current_dir(root)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            Ok(Connection {
                writer: Box::new(child.stdin.take().unwrap()),
                reader: Box::new(child.stdout.take().unwrap()),
                stderr: child.stderr.take().map(StderrTail::capture),
                child: Some(child),
            })
        });
        let ask = |manager: &mut LspManager| {
            let request = LspRequest::Symbols { path: file.clone(), language_id: "typescript", text: text.into() };
            manager.request(None, ServerId::TypeScript, &root, request);
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                if let Some((_, answer)) = manager.poll().pop() {
                    return answer;
                }
                assert!(Instant::now() < deadline, "no answer");
                thread::sleep(Duration::from_millis(20));
            }
        };
        // Every process working in the temporary folder: the server and its tsservers.
        let pids = || -> Vec<String> {
            std::fs::read_dir("/proc")
                .unwrap()
                .flatten()
                .filter(|e| std::fs::read_link(e.path().join("cwd")).is_ok_and(|cwd| cwd == root))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        };
        // The worker logs where it was created: capture the whole session.
        let ((), log) = crate::telemetry::capture(|| {
            let mut manager = LspManager::with_launcher(launcher);
            assert!(matches!(ask(&mut manager), LspResponse::Symbols(Ok(s)) if s.iter().any(|s| s.name == "hello")));
            let before = pids();
            assert!(!before.is_empty());
            Command::new("kill").arg("-KILL").args(&before).status().unwrap();

            let answer = ask(&mut manager);
            assert!(answer.error().is_some(), "the request that meets the dead server fails: {answer:?}");
            let again = ask(&mut manager);
            assert!(matches!(&again, LspResponse::Symbols(Ok(s)) if s.iter().any(|s| s.name == "hello")), "{again:?}");
            assert!(!pids().iter().any(|pid| before.contains(pid)), "the dead processes were reaped");
            let status = manager.status(ServerId::TypeScript, &root);
            assert!(matches!(status, Some(ServerStatus::Ready | ServerStatus::Indexing)), "{status:?}");
        });
        let exits = log.lines().filter(|l| l.contains(r#""message":"language server exited""#)).count();
        assert_eq!(exits, 1, "{log}");
        assert!(log.contains("language server restarted"), "{log}");
    }

    #[test]
    fn spawn_server_explains_a_missing_command() {
        // SAFETY: tests in this binary don't read this variable concurrently.
        unsafe { std::env::set_var("SPATIALCODING_LSP_GO", "/nonexistent/gopls-for-test") };
        let err = spawn_server(ServerId::Go, Path::new("/")).err().unwrap();
        unsafe { std::env::remove_var("SPATIALCODING_LSP_GO") };
        assert!(err.contains("/nonexistent/gopls-for-test"), "{err}");
        assert!(err.contains("SPATIALCODING_LSP_GO"), "{err}");
    }
}
