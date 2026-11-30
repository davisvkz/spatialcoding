//! "Open GitHub repository": asks for a public repository and opens it from
//! the GitHub API, without a clone. The tree is read first; each file's text
//! is fetched when the file is opened (`server::github`).

use std::sync::mpsc::Receiver;

use crate::server::github::{self, GitHubClient, RemoteRepo, RepoRef, RepoTree};
use crate::state::AppState;

/// What the app knows of GitHub: the dialog, a tree on its way and the
/// repository that is open, if it came from there.
#[derive(Default)]
pub struct GitHubState {
    pub dialog_open: bool,
    pub input: String,
    /// The tree being read, and the name it was asked by.
    loading: Option<(String, Receiver<Result<RepoTree, String>>)>,
    pub error: Option<String>,
    pub remote: Option<RemoteRepo>,
    /// Another API than GitHub's own (`SPATIALCODING_GITHUB_API` otherwise):
    /// a local server in a test.
    pub api: Option<String>,
    /// Another folder than [`github::cache_dir`] for what is fetched.
    pub cache: Option<std::path::PathBuf>,
}

impl GitHubState {
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }

    fn client(&self) -> GitHubClient {
        self.api.as_deref().map_or_else(GitHubClient::default, GitHubClient::new)
    }
}

/// Starts reading the tree of the repository `text` names. The answer is
/// taken by [`poll`]; an error (a name that is not one) is kept for the dialog.
pub fn open(state: &mut AppState, text: &str, wake: impl FnOnce() + Send + 'static) -> Result<(), String> {
    let repo = RepoRef::parse(text).inspect_err(|error| state.github.error = Some(error.clone()))?;
    state.github.error = None;
    state.github.loading = Some((repo.name(), github::fetch_tree(state.github.client(), repo, wake)));
    Ok(())
}

/// Takes what the workers answered. Returns the folder to open when a tree
/// arrived, and the files whose text was written, to be read again.
pub fn poll(state: &mut AppState, wake: &dyn Fn() -> Box<dyn FnOnce() + Send>) -> (Option<std::path::PathBuf>, Vec<std::path::PathBuf>) {
    let mut folder = None;
    if let Some((name, receiver)) = &state.github.loading
        && let Ok(answer) = receiver.try_recv()
    {
        let name = name.clone();
        state.github.loading = None;
        let cache = state.github.cache.clone().unwrap_or_else(github::cache_dir);
        match answer.and_then(|tree| RemoteRepo::create(&cache, tree, state.github.client())) {
            Ok(remote) => {
                let cut = if remote.tree.truncated { " (GitHub cut the list: the repository is very large)" } else { "" };
                crate::ui::toast::push(state, format!("{name} at {}: {} files{cut}", remote.tree.reference, remote.tree.files.len()));
                folder = Some(remote.root.clone());
                state.github.remote = Some(remote);
                state.github.dialog_open = false;
            }
            Err(error) => state.github.error = Some(error),
        }
    }
    // The repository is only the open folder while it is the open folder.
    if folder.is_none()
        && state.github.remote.as_ref().is_some_and(|remote| state.loaded_dir.as_deref() != Some(remote.root.as_path()))
    {
        state.github.remote = None;
    }
    let mut written = Vec::new();
    if let Some(remote) = &mut state.github.remote {
        // A file on the canvas without its text: ask for it, once.
        let wanted: Vec<std::path::PathBuf> =
            state.node_store.file_nodes.values().map(|node| node.path.clone()).filter(|path| remote.needs(path)).collect();
        for path in wanted {
            remote.request(&path, wake());
        }
        let (texts, errors) = remote.take_answers();
        written = texts;
        for error in errors {
            crate::ui::toast::push(state, error);
        }
    }
    (folder, written)
}

/// The dialog itself.
pub fn draw(ctx: &egui::Context, state: &mut AppState) {
    if !state.github.dialog_open {
        return;
    }
    let mut open = true;
    let mut submit = false;
    egui::Window::new("Open GitHub repository")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, -80.0])
        .show(ctx, |ui| {
            ui.label("A public repository, read from GitHub without a clone:");
            let field = ui.add(
                egui::TextEdit::singleline(&mut state.github.input)
                    .hint_text("owner/repo, owner/repo@branch or a github.com URL")
                    .desired_width(f32::INFINITY),
            );
            field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "GitHub repository"));
            submit |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let loading = state.github.is_loading();
                submit |= ui.add_enabled(!loading && !state.github.input.trim().is_empty(), egui::Button::new("Open repository")).clicked();
                if loading {
                    ui.spinner();
                    ui.label("Reading the file tree\u{2026}");
                }
            });
            if let Some(error) = &state.github.error {
                ui.add_space(4.0);
                ui.colored_label(crate::ui::tokens::tokens().danger, error);
            }
            ui.add_space(4.0);
            ui.weak("The files are listed at once; the text of each is fetched when it is opened. No token is sent, so GitHub allows 60 requests an hour.");
        });
    if submit && !state.github.is_loading() {
        let (text, ctx) = (state.github.input.clone(), ctx.clone());
        let _ = open_named(state, &text, ctx);
    }
    if !open {
        state.github.dialog_open = false;
    }
}

fn open_named(state: &mut AppState, text: &str, ctx: egui::Context) -> Result<(), String> {
    open(state, text, move || ctx.request_repaint())
}
