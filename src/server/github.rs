//! Public GitHub repositories read through the REST API, without a clone.
//!
//! Two things are asked of GitHub: the file tree of a repository at a ref
//! (`GET /repos/{owner}/{repo}/git/trees/{ref}?recursive=1`) and the content
//! of one file (`GET /repos/{owner}/{repo}/contents/{path}?ref={ref}`), which
//! is only asked when the file is opened. [`GitHubClient`] makes the calls
//! and says what went wrong in words a person can act on; [`RemoteRepo`]
//! turns a tree into a folder of the cache whose files are empty until they
//! are fetched, so the rest of the app, which reads files from disk, needs
//! nothing new to show them.
//!
//! No token is sent: only public repositories can be read, at the rate
//! GitHub gives anonymous callers (60 requests an hour).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use serde_json::Value;

/// Where the API is, unless `SPATIALCODING_GITHUB_API` says otherwise (a
/// GitHub Enterprise host, or a local server in a test).
pub const DEFAULT_API: &str = "https://api.github.com";
/// The largest answer that is read: a tree of a very large repository.
const MAX_ANSWER_BYTES: u64 = 64 * 1024 * 1024;
/// The largest file that is fetched; a larger one stays empty with a notice.
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// A repository and, optionally, the branch, tag or commit to read it at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRef {
    pub owner: String,
    pub repo: String,
    /// `None`: the repository's default branch.
    pub reference: Option<String>,
}

impl RepoRef {
    /// Reads `owner/repo`, `owner/repo@ref`, or a `github.com` URL of the
    /// repository or of one of its trees.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let rest = [
            "https://github.com/",
            "http://github.com/",
            "github.com/",
            "git@github.com:",
        ]
        .iter()
        .find_map(|prefix| text.strip_prefix(prefix))
        .unwrap_or(text);
        let (path, mut reference) = match rest.split_once('@') {
            Some((path, reference)) => (path, Some(reference.to_owned())),
            None => (rest, None),
        };
        let mut parts = path.trim_matches('/').split('/');
        let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
            return Err(
                "Write the repository as owner/repo, for example BurntSushi/ripgrep".into(),
            );
        };
        // `.../tree/<ref>` of a repository page.
        if parts.next() == Some("tree") {
            let branch: Vec<&str> = parts.collect();
            if !branch.is_empty() {
                reference = Some(branch.join("/"));
            }
        }
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        let valid = |name: &str| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        if !valid(owner) || !valid(repo) {
            return Err(format!(
                "'{text}' is not a repository name: write owner/repo"
            ));
        }
        if reference.as_deref().is_some_and(str::is_empty) {
            reference = None;
        }
        Ok(Self {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            reference,
        })
    }

    pub fn name(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }
}

/// A file of a repository's tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    /// From the repository's root, with `/`.
    pub path: String,
    pub size: u64,
}

/// The files of a repository at a ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoTree {
    pub repo: RepoRef,
    /// The ref the tree was read at: the one asked for, or the default branch.
    pub reference: String,
    /// The tree's own hash, which names what was read.
    pub sha: String,
    pub files: Vec<TreeEntry>,
    /// GitHub cut the list (more than 100 000 entries or 7 MB).
    pub truncated: bool,
}

/// Talks to the GitHub REST API.
#[derive(Clone)]
pub struct GitHubClient {
    agent: ureq::Agent,
    api: String,
}

impl Default for GitHubClient {
    fn default() -> Self {
        Self::new(
            &std::env::var("SPATIALCODING_GITHUB_API").unwrap_or_else(|_| DEFAULT_API.to_owned()),
        )
    }
}

impl GitHubClient {
    pub fn new(api: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent("spatialcoding")
            // The status is read here, to say what a 403 or a 404 means.
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            api: api.trim_end_matches('/').to_owned(),
        }
    }

    /// One GET of the API, as JSON. `what` names the thing asked for in the
    /// error a person reads.
    fn get(&self, path: &str, what: &str) -> Result<Value, String> {
        let url = format!("{}{path}", self.api);
        let mut response = self
            .agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()
            .map_err(|e| format!("Could not reach GitHub: {e}"))?;
        let status = response.status().as_u16();
        let header = |name: &str| {
            response
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        let (remaining, reset) = (header("x-ratelimit-remaining"), header("x-ratelimit-reset"));
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_string()
            .map_err(|e| format!("GitHub's answer could not be read: {e}"))?;
        match status {
            200 => {
                serde_json::from_str(&body).map_err(|e| format!("GitHub's answer is not JSON: {e}"))
            }
            404 => Err(format!(
                "{what} was not found on GitHub. It may be private, or the name may be wrong."
            )),
            403 | 429 if remaining.as_deref() == Some("0") => {
                Err(rate_limit_message(reset.as_deref()))
            }
            401 | 403 => Err(format!(
                "GitHub refused to show {what}: only public repositories can be read."
            )),
            _ => {
                let message = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|v| v["message"].as_str().map(str::to_owned));
                Err(format!(
                    "GitHub answered {status}{}",
                    message.map_or(String::new(), |m| format!(": {m}"))
                ))
            }
        }
    }

    /// The branch a repository is read at when none is asked for.
    pub fn default_branch(&self, repo: &RepoRef) -> Result<String, String> {
        let info = self.get(
            &format!("/repos/{}/{}", repo.owner, repo.repo),
            &repo.name(),
        )?;
        info["default_branch"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "GitHub did not say which branch is the default".to_owned())
    }

    /// The files of `repo` at its ref (or its default branch), in one call.
    pub fn tree(&self, repo: &RepoRef) -> Result<RepoTree, String> {
        let reference = match &repo.reference {
            Some(reference) => reference.clone(),
            None => self.default_branch(repo)?,
        };
        let path = format!(
            "/repos/{}/{}/git/trees/{}?recursive=1",
            repo.owner,
            repo.repo,
            encode(&reference)
        );
        let answer = self.get(&path, &format!("{} at {reference}", repo.name()))?;
        let entries = answer["tree"]
            .as_array()
            .ok_or("GitHub's answer has no tree")?;
        let mut files: Vec<TreeEntry> = entries
            .iter()
            .filter(|entry| entry["type"] == "blob")
            .filter_map(|entry| {
                Some(TreeEntry {
                    path: entry["path"].as_str()?.to_owned(),
                    size: entry["size"].as_u64().unwrap_or(0),
                })
            })
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(RepoTree {
            repo: repo.clone(),
            reference,
            sha: answer["sha"].as_str().unwrap_or_default().to_owned(),
            files,
            truncated: answer["truncated"].as_bool().unwrap_or(false),
        })
    }

    /// The text of one file at `reference`.
    pub fn file(&self, repo: &RepoRef, reference: &str, path: &str) -> Result<String, String> {
        use base64::Engine as _;
        let encoded: Vec<String> = path.split('/').map(encode).collect();
        let url = format!(
            "/repos/{}/{}/contents/{}?ref={}",
            repo.owner,
            repo.repo,
            encoded.join("/"),
            encode(reference)
        );
        let answer = self.get(&url, path)?;
        if answer["type"] != "file" {
            return Err(format!("{path} is not a file"));
        }
        if answer["size"].as_u64().unwrap_or(0) > MAX_FILE_BYTES {
            return Err(format!(
                "{path} is larger than {} MB and was not fetched",
                MAX_FILE_BYTES / 1024 / 1024
            ));
        }
        let content: String = answer["content"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(content)
            .map_err(|e| format!("{path}: GitHub's content could not be decoded: {e}"))?;
        String::from_utf8(bytes).map_err(|_| format!("{path} is not text"))
    }
}

/// What a 403 with no requests left means, with when to try again.
fn rate_limit_message(reset: Option<&str>) -> String {
    let wait = reset.and_then(|at| at.parse::<u64>().ok()).and_then(|at| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        Some(at.saturating_sub(now).div_ceil(60))
    });
    match wait {
        Some(minutes) if minutes > 0 => {
            format!("GitHub's limit for anonymous requests (60 an hour) is used up. It resets in about {minutes} min.")
        }
        _ => "GitHub's limit for anonymous requests (60 an hour) is used up. Try again in a while."
            .to_owned(),
    }
}

/// A path segment or a query value, percent-encoded.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A relative path of a tree made safe to join to the cache folder: no
/// empty, `.` or `..` segment, no drive or root. `None` for one that is not.
fn safe_relative(path: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':', '\0']) {
            return None;
        }
        out.push(part);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// The answer of a worker: a file's text, or why it could not be fetched.
type Fetched = (PathBuf, Result<String, String>);

/// A repository opened from GitHub: its folder in the cache and which of its
/// files have their text.
pub struct RemoteRepo {
    pub tree: RepoTree,
    /// The folder the app has open: one empty file per file of the tree
    /// until its text is fetched.
    pub root: PathBuf,
    client: GitHubClient,
    fetched: HashSet<PathBuf>,
    asked: HashSet<PathBuf>,
    answers: (mpsc::Sender<Fetched>, Receiver<Fetched>),
}

impl RemoteRepo {
    /// Lays the tree out under `cache` as `<owner>/<repo>@<sha>` and returns
    /// the repository. A file that already has text there (an earlier
    /// session) keeps it and counts as fetched.
    pub fn create(cache: &Path, tree: RepoTree, client: GitHubClient) -> Result<Self, String> {
        let short: String = tree.sha.chars().take(12).collect();
        let root = cache
            .join(&tree.repo.owner)
            .join(format!("{}@{short}", tree.repo.repo));
        let mut fetched = HashSet::new();
        for entry in &tree.files {
            let Some(relative) = safe_relative(&entry.path) else {
                continue;
            };
            let path = root.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            let kept = std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 0);
            if !kept {
                std::fs::write(&path, "").map_err(|e| format!("{}: {e}", path.display()))?;
            }
            // A file with no bytes on GitHub has nothing to fetch.
            if kept || entry.size == 0 {
                fetched.insert(path);
            }
        }
        let root = root.canonicalize().unwrap_or(root);
        let fetched = fetched
            .into_iter()
            .map(|path| path.canonicalize().unwrap_or(path))
            .collect();
        Ok(Self {
            tree,
            root,
            client,
            fetched,
            asked: HashSet::new(),
            answers: mpsc::channel(),
        })
    }

    /// Whether `path` is a file of this repository whose text was not fetched.
    pub fn needs(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
            && !self.fetched.contains(path)
            && self.relative(path).is_some()
    }

    fn relative(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.root).ok()?;
        let text = relative
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        self.tree
            .files
            .iter()
            .any(|entry| entry.path == text)
            .then_some(text)
    }

    /// Asks for the text of `path` on a worker thread, once. `wake` is called
    /// when the answer is in, to draw a frame.
    pub fn request(&mut self, path: &Path, wake: impl FnOnce() + Send + 'static) {
        if !self.needs(path) || !self.asked.insert(path.to_path_buf()) {
            return;
        }
        let Some(relative) = self.relative(path) else {
            return;
        };
        let (client, repo, reference) = (
            self.client.clone(),
            self.tree.repo.clone(),
            self.tree.sha.clone(),
        );
        let (sender, path) = (self.answers.0.clone(), path.to_path_buf());
        std::thread::spawn(move || {
            let _span = tracing::debug_span!("github file", repo = %repo.name(), path = %relative)
                .entered();
            // The tree's hash names exactly what was listed, whatever the
            // branch has become since.
            let answer = client.file(&repo, &reference, &relative);
            if let Err(e) = &answer {
                crate::telemetry::job_failed(e);
            }
            let _ = sender.send((path, answer));
            wake();
        });
    }

    /// The files being fetched now.
    pub fn pending(&self) -> usize {
        self.asked.len()
    }

    /// Writes the texts that arrived into the cache and returns their paths
    /// and the errors of the ones that failed. A file that failed can be
    /// asked for again.
    pub fn take_answers(&mut self) -> (Vec<PathBuf>, Vec<String>) {
        let (mut written, mut errors) = (Vec::new(), Vec::new());
        while let Ok((path, answer)) = self.answers.1.try_recv() {
            self.asked.remove(&path);
            match answer.and_then(|text| {
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
            }) {
                Ok(()) => {
                    self.fetched.insert(path.clone());
                    written.push(path);
                }
                Err(error) => errors.push(error),
            }
        }
        (written, errors)
    }
}

/// Reads the tree of `repo` on a worker thread; `wake` is called when the
/// answer is in.
pub fn fetch_tree(
    client: GitHubClient,
    repo: RepoRef,
    wake: impl FnOnce() + Send + 'static,
) -> Receiver<Result<RepoTree, String>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _span = tracing::info_span!("github tree", repo = %repo.name()).entered();
        let answer = client.tree(&repo);
        match &answer {
            Ok(tree) => tracing::debug!(files = tree.files.len(), "github tree read"),
            Err(e) => crate::telemetry::job_failed(e),
        }
        let _ = sender.send(answer);
        wake();
    });
    receiver
}

/// Where the repositories read from GitHub are kept: `github` beside the
/// settings file, or under the system's temporary folder without one.
pub fn cache_dir() -> PathBuf {
    crate::settings_store::default_path()
        .and_then(|settings| settings.parent().map(|dir| dir.join("github")))
        .unwrap_or_else(|| std::env::temp_dir().join("spatial-github"))
}

#[cfg(test)]
pub(crate) mod fake {
    //! A GitHub that answers from a table, on a local port.

    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// What the fake server answers a path with: a status, extra headers and a body.
    pub type Answer = (u16, Vec<(&'static str, String)>, String);

    pub struct FakeGitHub {
        pub api: String,
        /// The paths asked, in order.
        pub seen: Arc<Mutex<Vec<String>>>,
    }

    /// Serves `answer(path)` for every request until the process ends.
    pub fn serve(answer: impl Fn(&str) -> Answer + Send + 'static) -> FakeGitHub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    continue;
                }
                // Drain the headers.
                let mut line = String::new();
                while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                    line.clear();
                }
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                log.lock().unwrap().push(path.clone());
                let (status, headers, body) = answer(&path);
                let mut head = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                let _ = stream.write_all(format!("{head}\r\n{body}").as_bytes());
            }
        });
        FakeGitHub { api, seen }
    }

    /// A small public repository: `demo/shop`, default branch `trunk`.
    pub fn shop(path: &str) -> Answer {
        use base64::Engine as _;
        let ok = |body: serde_json::Value| (200, Vec::new(), body.to_string());
        let content = |text: &str| {
            ok(
                serde_json::json!({"type": "file", "size": text.len(), "encoding": "base64",
                "content": base64::engine::general_purpose::STANDARD.encode(text)}),
            )
        };
        match path {
            "/repos/demo/shop" => ok(serde_json::json!({"default_branch": "trunk"})),
            "/repos/demo/shop/git/trees/trunk?recursive=1"
            | "/repos/demo/shop/git/trees/v1?recursive=1" => ok(serde_json::json!({
                "sha": "abc123def4567890", "truncated": false,
                "tree": [
                    {"path": "src", "type": "tree"},
                    {"path": "src/main.rs", "type": "blob", "size": 34},
                    {"path": "src/util.rs", "type": "blob", "size": 18},
                    {"path": "README.md", "type": "blob", "size": 7},
                    {"path": "../escape.rs", "type": "blob", "size": 3},
                    {"path": "empty.txt", "type": "blob", "size": 0},
                ]
            })),
            "/repos/demo/shop/contents/src/main.rs?ref=abc123def4567890" => {
                content("mod util;\n\nfn main() { util::hello(); }\n")
            }
            "/repos/demo/shop/contents/src/util.rs?ref=abc123def4567890" => {
                content("pub fn hello() {}\n")
            }
            "/repos/demo/shop/contents/README.md?ref=abc123def4567890" => content("# shop\n"),
            _ => (404, Vec::new(), r#"{"message": "Not Found"}"#.to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(text: &str) -> RepoRef {
        RepoRef::parse(text).unwrap()
    }

    #[test]
    fn a_repository_is_named_as_owner_repo_or_by_its_url() {
        let plain = repo("BurntSushi/ripgrep");
        assert_eq!(
            (
                plain.owner.as_str(),
                plain.repo.as_str(),
                plain.reference.clone()
            ),
            ("BurntSushi", "ripgrep", None)
        );
        assert_eq!(repo(" demo/shop@v1.2 ").reference.as_deref(), Some("v1.2"));
        assert_eq!(repo("https://github.com/demo/shop"), repo("demo/shop"));
        assert_eq!(repo("https://github.com/demo/shop.git"), repo("demo/shop"));
        assert_eq!(repo("git@github.com:demo/shop.git"), repo("demo/shop"));
        assert_eq!(
            repo("https://github.com/demo/shop/tree/feature/x")
                .reference
                .as_deref(),
            Some("feature/x")
        );
        assert_eq!(repo("demo/shop").name(), "demo/shop");
        for wrong in ["", "shop", "demo/", "de mo/shop", "demo/sh?op"] {
            assert!(RepoRef::parse(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_tree_is_read_at_the_default_branch_and_lists_only_files() {
        let github = fake::serve(fake::shop);
        let client = GitHubClient::new(&github.api);
        let tree = client.tree(&repo("demo/shop")).unwrap();
        assert_eq!(
            (tree.reference.as_str(), tree.sha.as_str(), tree.truncated),
            ("trunk", "abc123def4567890", false)
        );
        let paths: Vec<&str> = tree.files.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "../escape.rs",
                "README.md",
                "empty.txt",
                "src/main.rs",
                "src/util.rs"
            ],
            "sorted, folders left out"
        );
        assert_eq!(tree.files[3].size, 34);
        // A ref that was asked for needs no question about the default branch.
        let before = github.seen.lock().unwrap().len();
        assert_eq!(client.tree(&repo("demo/shop@v1")).unwrap().reference, "v1");
        assert_eq!(github.seen.lock().unwrap().len() - before, 1);
    }

    #[test]
    fn a_file_is_fetched_on_demand_at_the_tree_that_was_listed() {
        let github = fake::serve(fake::shop);
        let client = GitHubClient::new(&github.api);
        let text = client
            .file(&repo("demo/shop"), "abc123def4567890", "src/util.rs")
            .unwrap();
        assert_eq!(text, "pub fn hello() {}\n");
        assert_eq!(
            github.seen.lock().unwrap().as_slice(),
            ["/repos/demo/shop/contents/src/util.rs?ref=abc123def4567890"]
        );
        let missing = client
            .file(&repo("demo/shop"), "abc123def4567890", "src/gone.rs")
            .unwrap_err();
        assert!(
            missing.contains("src/gone.rs") && missing.contains("not found"),
            "{missing}"
        );
    }

    #[test]
    fn errors_say_what_happened_in_words() {
        let reset = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 600;
        let github = fake::serve(move |path| match path {
            "/repos/limited/repo" => (
                403,
                vec![
                    ("x-ratelimit-remaining", "0".into()),
                    ("x-ratelimit-reset", reset.to_string()),
                ],
                "{}".into(),
            ),
            "/repos/private/repo" => (
                403,
                vec![("x-ratelimit-remaining", "41".into())],
                "{}".into(),
            ),
            "/repos/broken/repo" => (500, Vec::new(), r#"{"message": "Server Error"}"#.into()),
            "/repos/odd/repo" => (200, Vec::new(), "not json".into()),
            _ => (404, Vec::new(), "{}".into()),
        });
        let client = GitHubClient::new(&github.api);
        let error = |name: &str| client.tree(&repo(name)).unwrap_err();
        let limited = error("limited/repo");
        assert!(
            limited.contains("60 an hour") && limited.contains("min"),
            "{limited}"
        );
        assert!(error("private/repo").contains("only public repositories"));
        assert!(error("nobody/nothing").contains("was not found"));
        assert_eq!(error("broken/repo"), "GitHub answered 500: Server Error");
        assert!(error("odd/repo").contains("not JSON"));
        // Nothing listens there.
        let unreachable = GitHubClient::new("http://127.0.0.1:1")
            .tree(&repo("demo/shop"))
            .unwrap_err();
        assert!(
            unreachable.starts_with("Could not reach GitHub"),
            "{unreachable}"
        );
    }

    #[test]
    fn a_tree_becomes_a_folder_of_empty_files_that_fill_in_when_asked() {
        let github = fake::serve(fake::shop);
        let client = GitHubClient::new(&github.api);
        let cache = tempfile::tempdir().unwrap();
        let tree = client.tree(&repo("demo/shop")).unwrap();
        let mut remote = RemoteRepo::create(cache.path(), tree.clone(), client.clone()).unwrap();
        assert!(remote.root.ends_with("demo/shop@abc123def456"));
        let main = remote.root.join("src/main.rs");
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "",
            "listed, not fetched"
        );
        assert!(
            !cache.path().join("demo/escape.rs").exists()
                && !remote.root.join("../escape.rs").exists(),
            "a path out of the folder is dropped"
        );
        assert!(remote.needs(&main));
        assert!(
            !remote.needs(&remote.root.join("empty.txt")),
            "an empty file has nothing to fetch"
        );
        assert!(!remote.needs(Path::new("/elsewhere/src/main.rs")));
        assert!(!remote.needs(&remote.root.join("src/not_listed.rs")));
        let contents_asked = |github: &fake::FakeGitHub| {
            github
                .seen
                .lock()
                .unwrap()
                .iter()
                .filter(|p| p.contains("/contents/"))
                .count()
        };
        assert_eq!(
            contents_asked(&github),
            0,
            "no content before a file is opened"
        );

        // Asked twice, fetched once.
        let (woke, awake) = mpsc::channel();
        let wake = woke.clone();
        remote.request(&main, move || wake.send(()).unwrap());
        remote.request(&main, move || woke.send(()).unwrap());
        assert_eq!(remote.pending(), 1);
        awake.recv_timeout(Duration::from_secs(10)).unwrap();
        let (written, errors) = remote.take_answers();
        assert_eq!(
            (written.as_slice(), errors.len()),
            ([main.clone()].as_slice(), 0)
        );
        assert_eq!(
            std::fs::read_to_string(&main).unwrap(),
            "mod util;\n\nfn main() { util::hello(); }\n"
        );
        assert!(!remote.needs(&main));
        assert_eq!((remote.pending(), contents_asked(&github)), (0, 1));

        // The cache is kept: the same tree again finds the text there.
        let again = RemoteRepo::create(cache.path(), tree, client).unwrap();
        assert!(!again.needs(&main) && again.needs(&again.root.join("src/util.rs")));
    }

    #[test]
    fn paths_are_encoded_and_kept_inside_the_folder() {
        assert_eq!(encode("feature/x y"), "feature%2Fx%20y");
        assert_eq!(encode("v1.2-rc_3~"), "v1.2-rc_3~");
        assert_eq!(
            safe_relative("src/a b.rs"),
            Some(PathBuf::from("src/a b.rs"))
        );
        for unsafe_path in ["../x", "a/../../x", "/etc/passwd", "a//b", "c:\\x", ""] {
            assert_eq!(safe_relative(unsafe_path), None, "{unsafe_path:?}");
        }
    }
}
