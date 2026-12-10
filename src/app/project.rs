//! The folder the app shows: opening and closing it, and following what
//! changes under it on disk, in Git and on GitHub.

use std::path::PathBuf;

use super::{SpatialCodingApp, MAX_RECENT_FOLDERS};
use crate::fs::tree::TreeNode;
use crate::ui;
use crate::workspace;

impl SpatialCodingApp {
    /// Loads `dir` as the workspace, replacing whatever is on the canvas.
    #[tracing::instrument(level = "info", skip(self), fields(dir = %dir.display()))]
    pub fn open_folder(&mut self, dir: PathBuf) {
        self.forget_project();
        // The ignore list is per repository: the folder must be known first.
        self.state.loaded_dir = Some(dir.clone());
        self.file_tree = match self.load_tree(&dir) {
            Ok(tree) => Some(tree),
            Err(e) => {
                tracing::error!(dir = %dir.display(), error = %e, "folder not loaded");
                None
            }
        };
        self.watcher = start_watcher(&dir, &self.repaint);
        self.git_watcher = None;
        log_project_commit(dir.clone());
        let recents = &mut self.state.settings.recent_folders;
        recents.retain(|d| d != &dir);
        recents.insert(0, dir.clone());
        recents.truncate(MAX_RECENT_FOLDERS);
        // The positions the user gave in this project come back with it.
        let layouts = self.autosave.layouts_dir();
        self.state.pins = crate::layout::pins::PinStore::for_root(&dir, layouts);
        self.state.pins.set_shape(self.layout_mode.shape());
        self.state.loaded_dir = Some(dir);
        // The files that were open in this project, the camera and the level.
        if self.state.settings.restore_session {
            workspace::restore_session(&mut self.state);
        }
    }

    /// Clears what the canvas and the Changes panel hold of the folder that
    /// was open.
    fn forget_project(&mut self) {
        workspace::clear_canvas(&mut self.state);
        // Asked again on the next frame, for the new folder.
        self.state.changes.reset();
        self.state.diff = None;
        self.state.folder_files_cache.replace(None);
    }

    /// The Workspace tree of `dir`: without the ignored paths, unless
    /// Workspace › Show ignored files is on.
    pub(super) fn load_tree(&self, dir: &std::path::Path) -> std::io::Result<TreeNode> {
        crate::fs::loader::load_directory_filtered(dir, dir, self.state.settings.show_dot_folders, &self.tree_ignore())
    }

    /// The paths the Workspace tree and the watcher leave out: the ignored
    /// ones, unless Workspace › Show ignored files is on.
    fn tree_ignore(&self) -> crate::fs::ignore::IgnoreSet {
        if self.state.settings.show_ignored {
            crate::fs::ignore::IgnoreSet::default()
        } else {
            self.state.ignore_set()
        }
    }

    /// Reads the Workspace tree of the loaded folder again, keeping the
    /// folders that were expanded.
    fn reload_tree(&mut self) {
        if let Some(dir) = self.state.loaded_dir.clone()
            && let Ok(mut tree) = self.load_tree(&dir)
        {
            if let Some(old) = &self.file_tree {
                tree.copy_expanded_from(old);
            }
            self.file_tree = Some(tree);
        }
    }

    /// Starts the Git state watcher once Git has said where the repository
    /// is, and turns what it sees into a debounced refresh of the Changes.
    pub(super) fn follow_git_state(&mut self, ctx: &egui::Context, now: f64) {
        match self.state.changes.git_dirs() {
            Some((git_dir, common_dir)) => {
                let watching_them = self.git_watcher.as_ref().is_some_and(|w| w.dirs() == (git_dir, common_dir));
                if !watching_them {
                    self.git_watcher = start_git_watcher(git_dir, common_dir, &self.repaint);
                }
            }
            None if matches!(self.state.changes.status, crate::git::changes::ChangesStatus::Unavailable(_)) => {
                self.git_watcher = None;
            }
            None => {}
        }
        if self.git_watcher.as_ref().is_some_and(|w| w.take_changed()) {
            self.state.changes.schedule_refresh(now, crate::git::changes::GIT_STATE_DEBOUNCE_SECONDS);
        }
        // While a status runs the loading check already wakes the UI; the
        // scheduled refresh is due as soon as it ends.
        if !self.state.changes.is_loading()
            && let Some(wait) = self.state.changes.scheduled_in(now)
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait.max(0.01)));
        }
    }

    /// Takes what GitHub answered: opens the folder of a tree that arrived,
    /// asks for the text of the files on the canvas that have none yet, and
    /// reads again the ones whose text was written.
    pub(super) fn follow_github(&mut self) {
        let ctx = self.repaint.clone();
        let wake = move || -> Box<dyn FnOnce() + Send> {
            let ctx = ctx.clone();
            Box::new(move || ctx.request_repaint())
        };
        let (folder, written) = ui::github_dialog::poll(&mut self.state, &wake);
        if let Some(folder) = folder {
            self.open_folder(folder);
        }
        if !written.is_empty() {
            let batch = crate::fs::watcher::WatchBatch { modified: written, ..Default::default() };
            let applied = workspace::apply_fs_changes(&mut self.state, &batch);
            for path in &applied.reloaded {
                self.highlighter.invalidate(path);
            }
        }
    }

    /// Applies what the watcher saw on disk to the canvas and the file tree.
    pub(super) fn follow_disk(&mut self) {
        if self.watcher.is_none() {
            return;
        }
        let ignore = self.tree_ignore();
        let Some(watcher) = &mut self.watcher else { return };
        let batch = watcher.poll_changes(self.state.settings.show_dot_folders, &ignore);
        if batch.is_empty() {
            return;
        }
        self.state.reach.disk_changed_at(&batch);
        let applied = workspace::apply_fs_changes(&mut self.state, &batch);
        for path in &applied.reloaded {
            self.highlighter.invalidate(path);
        }
        if applied.tree_stale || batch.rules_changed {
            self.reload_tree();
        }
    }

    /// What commands asked of the shell: the native folder dialog.
    pub(super) fn run_app_actions(&mut self) {
        for action in std::mem::take(&mut self.state.pending_app_actions) {
            match action {
                crate::commands::AppAction::PickFolder => {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.open_folder(dir);
                    }
                }
                crate::commands::AppAction::OpenFolder(dir) => self.open_folder(dir),
                crate::commands::AppAction::ReloadTree => {
                    self.state.folder_files_cache.replace(None);
                    self.reload_tree();
                }
                crate::commands::AppAction::CloseFolder => {
                    self.forget_project();
                    self.state.loaded_dir = None;
                    self.file_tree = None;
                    self.watcher = None;
                    self.git_watcher = None;
                }
            }
        }
    }
}

fn start_git_watcher(
    git_dir: &std::path::Path,
    common_dir: &std::path::Path,
    ctx: &egui::Context,
) -> Option<crate::git::watch::GitStateWatcher> {
    let ctx = ctx.clone();
    match crate::git::watch::GitStateWatcher::new(git_dir, common_dir, move || ctx.request_repaint()) {
        Ok(watcher) => Some(watcher),
        Err(e) => {
            tracing::warn!(dir = %git_dir.display(), error = %e, "not watching for Git changes");
            None
        }
    }
}

fn start_watcher(dir: &std::path::Path, ctx: &egui::Context) -> Option<crate::fs::watcher::FileWatcher> {
    let ctx = ctx.clone();
    match crate::fs::watcher::FileWatcher::new(dir, move || ctx.request_repaint()) {
        Ok(watcher) => Some(watcher),
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = %e, "not watching for changes");
            None
        }
    }
}

/// Logs the branch and `HEAD` commit of the folder just opened, so a log
/// says which tree a scan or diff ran on (TASK-137). Off the UI thread: it
/// runs three `git` commands.
fn log_project_commit(dir: PathBuf) {
    let spawned = std::thread::Builder::new().name("project-commit".into()).spawn(move || {
        match crate::git::repo::GitRepo::open(&dir) {
            Some(repo) => tracing::info!(
                dir = %dir.display(),
                branch = repo.current_branch(),
                commit = repo.head_commit(),
                "project opened"
            ),
            None => tracing::info!(dir = %dir.display(), "project opened, not a Git repository"),
        }
    });
    if let Err(e) = spawned {
        tracing::debug!(error = %e, "project commit not logged");
    }
}
