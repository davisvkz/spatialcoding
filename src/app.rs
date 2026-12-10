//! The desktop app: one [`SpatialCodingApp`] holds the state and draws a
//! frame of it. This file keeps the struct, its public API, the settings it
//! persists and the frame loop; the child modules hold the rest by concern:
//!
//! - `project`: opening and closing a folder, following disk, Git and GitHub.
//! - `level`: laying the files out and keeping the view when the level changes.
//! - `canvas`: the canvas of a frame, its input and what floats over it.
//! - `picking`: what is under the pointer: symbols, tokens, cards.
//! - `folders`, `files`, `edges`: painting the folders, the file nodes and the wires.
//! - `welcome`: the screen shown while no folder is open.

mod canvas;
mod edges;
mod files;
mod folders;
mod level;
mod picking;
mod ports;
mod project;
mod welcome;

use std::collections::HashMap;
use std::path::PathBuf;

use crate::canvas::minimap::Minimap;
use crate::canvas::semantic::{CanvasMode, SemanticCache};
use crate::cli::StartupOptions;
use crate::edges::renderer as edge_renderer;
use crate::fs::tree::TreeNode;
use crate::highlight::syntect_hl::Highlighter;
use crate::input;
use crate::state::AppState;
use crate::ui;
use crate::workspace;

/// Folders remembered for the repository dropdown.
const MAX_RECENT_FOLDERS: usize = 8;
/// The room the canvas keeps under it, above the edge of the window.
const CANVAS_MARGIN_BOTTOM: i8 = 4;

pub struct SpatialCodingApp {
    state: AppState,
    file_tree: Option<TreeNode>,
    highlighter: Highlighter,
    minimap: Minimap,
    /// Where the panel settings are kept, when persistence is on (binary only).
    settings_path: Option<PathBuf>,
    /// The JSON last written to `settings_path`, to skip unchanged writes.
    saved_settings: String,
    /// When the settings were last compared with `saved_settings`.
    settings_checked_at: f64,
    /// When the pins were last written (they are written about once a second).
    pins_checked_at: f64,
    /// `--layout` was asked: lay out again once the language servers have
    /// answered, since the dependency edges arrive in the background.
    layout_when_indexed: bool,
    /// Follows the loaded folder on disk; `None` until a folder is open or
    /// when the platform refused to watch it.
    watcher: Option<crate::fs::watcher::FileWatcher>,
    /// Follows `HEAD`, the index and the branches of the loaded folder's
    /// repository, which the file watcher cannot see; `None` until Git has
    /// said where they are, outside a repository, or when the platform
    /// refused.
    git_watcher: Option<crate::git::watch::GitStateWatcher>,
    /// Wakes the UI from the watcher's thread.
    repaint: egui::Context,
    /// Tokens of the pinned symbol graphs painted this frame.
    pin_marks: Vec<ui::pin_overlay::PinMark>,
    semantic_blocks: SemanticCache,
    /// The level the files were last laid out for: when the level now lays
    /// them out at another shape, they are laid out again.
    layout_mode: CanvasMode,
    /// The wire of a semantic level under the pointer, as of the last frame:
    /// a click on it selects the two files it joins.
    hovered_wire: Option<edge_renderer::WireHover>,
    /// The cards that changed in the comparison of the Changes panel, by
    /// file node and first line; read once a frame.
    changed_cards: HashMap<u64, HashMap<usize, crate::git::structural::ChangeState>>,
    /// The socket MCP agents reach this app through (binary only).
    /// Logs the frames over the slow-frame threshold and a summary of the
    /// frame times; only when `FrameWatch::enabled` (the binary).
    frames: crate::telemetry::FrameWatch,
    #[cfg(unix)]
    bridge: Option<crate::server::bridge::Bridge>,
}

impl SpatialCodingApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        ui::icons::install(&cc.egui_ctx);
        let state = AppState::default();
        ui::theme::apply_style(&cc.egui_ctx, &state.theme);
        Self {
            state,
            file_tree: None,
            highlighter: Highlighter::new(),
            minimap: Minimap::default(),
            settings_path: None,
            saved_settings: String::new(),
            settings_checked_at: 0.0,
            pins_checked_at: 0.0,
            layout_when_indexed: false,
            watcher: None,
            git_watcher: None,
            repaint: cc.egui_ctx.clone(),
            pin_marks: Vec::new(),
            semantic_blocks: SemanticCache::default(),
            layout_mode: CanvasMode::Code,
            hovered_wire: None,
            changed_cards: HashMap::new(),
            frames: crate::telemetry::FrameWatch::from_env(),
            #[cfg(unix)]
            bridge: None,
        }
    }

    /// Starts the socket an MCP server (`spatialcoding --mcp`) connects to.
    /// Off by default so tests do not open sockets.
    #[cfg(unix)]
    pub fn enable_bridge(&mut self) {
        self.enable_bridge_in(&crate::server::bridge::socket_dir());
    }

    /// Like [`Self::enable_bridge`], with the socket in `dir`.
    #[cfg(unix)]
    pub fn enable_bridge_in(&mut self, dir: &std::path::Path) {
        match crate::server::bridge::Bridge::start(dir, self.repaint.clone()) {
            Ok(bridge) => {
                self.state.mcp_socket = Some(bridge.path().to_path_buf());
                self.bridge = Some(bridge);
            }
            Err(e) => tracing::warn!(error = %e, "MCP bridge not started"),
        }
    }

    #[cfg(not(unix))]
    pub fn enable_bridge(&mut self) {}

    /// Answers the tool calls agents sent since the last frame.
    #[cfg(unix)]
    fn serve_agents(&mut self) {
        let Some(bridge) = &self.bridge else { return };
        self.state.agents = bridge.agents();
        for call in bridge.poll() {
            let result = crate::server::api::handle(&mut self.state, &call.tool, &call.args);
            let _ = call.reply.send(result);
        }
        self.run_app_actions();
    }

    #[cfg(not(unix))]
    fn serve_agents(&mut self) {}

    /// How many files were highlighted since the start: a test reads it to
    /// see that a change of canvas mode highlights nothing again.
    pub fn highlighted_files(&self) -> usize {
        self.highlighter.highlighted_files()
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    /// Where the card that starts on `line` of file `id` is on the screen,
    /// at Module and Code; `None` at the other levels and for a line no
    /// card starts on.
    pub fn card_on_screen(&self, id: u64, line: usize) -> Option<egui::Rect> {
        let node = self.state.node_store.get_file(id).filter(|node| node.cards().is_some())?;
        self.semantic_blocks.card_starting_at(id, line, &level::semantic_area(&self.state, node))
    }

    /// Loads the panel settings from `path`, when it exists, and saves them
    /// back there whenever they change. Off unless called: tests never touch
    /// the user's settings.
    pub fn enable_settings_persistence(&mut self, path: PathBuf) {
        if let Some(saved) = crate::settings_store::load(&path) {
            saved.apply(&mut self.state);
        }
        self.saved_settings = crate::settings_store::to_json(
            &crate::settings_store::PersistedSettings::capture(&self.state),
        );
        self.settings_path = Some(path);
    }

    /// The directory the pins files go in, next to the settings; `None` when
    /// the settings are not kept.
    fn layouts_dir(&self) -> Option<PathBuf> {
        Some(self.settings_path.as_ref()?.parent()?.join("layouts"))
    }

    /// Writes the pins when they changed, at most about once a second.
    fn save_pins_if_changed(&mut self, now: f64) {
        if now - self.pins_checked_at < 1.0 {
            return;
        }
        self.pins_checked_at = now;
        // What is on the canvas is remembered with the pins.
        if self.state.settings.restore_session && self.state.pins.root() == self.state.loaded_dir.as_deref() {
            let session = workspace::capture_session(&self.state);
            self.state.pins.set_session(session);
        }
        self.state.pins.save_if_changed();
    }

    /// Writes the settings when they changed, at most about once a second.
    fn save_settings_if_changed(&mut self, now: f64) {
        let Some(path) = &self.settings_path else {
            return;
        };
        if now - self.settings_checked_at < 1.0 {
            return;
        }
        self.settings_checked_at = now;
        let json = crate::settings_store::to_json(
            &crate::settings_store::PersistedSettings::capture(&self.state),
        );
        if json != self.saved_settings {
            if let Err(e) = crate::settings_store::save(path, &json) {
                tracing::warn!(path = %path.display(), error = %e, "could not save settings");
            }
            self.saved_settings = json;
        }
    }

    pub fn file_tree(&self) -> Option<&TreeNode> {
        self.file_tree.as_ref()
    }

    /// Applies command-line options: open the folder, open files, optionally
    /// lay them out, then fit the view to them on the first frame.
    pub fn apply_startup(&mut self, opts: &StartupOptions) {
        let Some(dir) = opts.dir.clone() else {
            return;
        };
        self.open_folder(dir);
        if opts.open_all {
            workspace::open_all_files(&mut self.state);
        }
        workspace::open_files(&mut self.state, &opts.open_paths());
        if opts.layout {
            self.apply_layout();
            self.layout_when_indexed = self.state.deps.is_waiting();
        }
        self.state.pending_fit = !self.state.node_store.file_nodes.is_empty();
    }

    /// Runs what the command palette picked.
    pub fn execute_command(&mut self, command: ui::command_palette::PaletteCommand) {
        use ui::command_palette::PaletteCommand as C;
        match command {
            C::Command(id) => {
                if let Err(e) = crate::commands::run(&mut self.state, id, &serde_json::Value::Null) {
                    tracing::warn!(command = ?id, error = %e, "command failed");
                }
            }
            C::GoToUi(id) => {
                let now = self.repaint.input(|i| i.time);
                crate::commands::go_to_ui(&mut self.state, id, now);
            }
            C::GoToFile(path) => {
                workspace::focus_location(&mut self.state, &path, 0);
            }
        }
        self.run_app_actions();
    }
}

impl eframe::App for SpatialCodingApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // What was dragged in the last second is not lost.
        self.state.pins.save_if_changed();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !crate::telemetry::FrameWatch::enabled() {
            self.update_frame(ctx);
            return;
        }
        self.frames.begin();
        let start = std::time::Instant::now();
        self.update_frame(ctx);
        let nodes = self.state.node_store.file_nodes.len();
        self.frames.record(start.elapsed(), nodes, self.state.edge_store.len());
    }
}

impl SpatialCodingApp {
    /// One frame of [`eframe::App::update`], timed there.
    fn update_frame(&mut self, ctx: &egui::Context) {
        profiling::function_scope!();
        let part = crate::probe::scope("shortcuts, actions, agents");
        input::handle_shortcuts(ctx, &mut self.state);
        self.run_app_actions();
        self.serve_agents();
        drop(part);
        let part = crate::probe::scope("undo snapshot");
        // Undo history: one snapshot per quiet moment of the canvas.
        let dragging = ctx.input(|i| i.pointer.any_down());
        let mark = crate::undo::Snapshot::mark(&self.state);
        let now = ctx.input(|i| i.time);
        let mut history = std::mem::take(&mut self.state.history);
        history.watch(mark, || crate::undo::Snapshot::capture(&self.state), dragging, now);
        self.state.history = history;
        drop(part);
        if self.state.history.is_settling() {
            ctx.request_repaint_after(std::time::Duration::from_millis(350));
        }
        let part = crate::probe::scope("poll_lsp");
        crate::workspace::poll_lsp(&mut self.state);
        drop(part);
        if crate::folder_imports::poll(&self.state) {
            // The folder's import links are being worked out again: the File
            // nodes actions follow them once they are in.
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let part = crate::probe::scope("relations");
        if crate::workspace::refresh_relations_in_background(&mut self.state, Some(ctx.clone()))
        {
            // The worker wakes the UI when done; this keeps a test's `run()` stepping.
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        drop(part);
        let part = crate::probe::scope("reach");
        crate::trace::reach::refresh(&mut self.state);
        drop(part);
        let part = crate::probe::scope("trace view");
        crate::trace::view::refresh(&mut self.state);
        drop(part);
        if self.state.reach.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        // Syntax trees parsed in the background: take in the finished ones.
        self.state.cst.poll(ctx, &self.state.node_store);
        let part = crate::probe::scope("follow_disk");
        self.follow_disk();
        drop(part);
        let part = crate::probe::scope("github, git state, changes");
        self.follow_github();
        if self.state.git_comparison.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // A pinned symbol's graph is on its way: nothing else wakes the UI.
        if self.state.lsp.pins.needs_polling() || self.state.lsp.importers.as_ref().is_some_and(|q| q.needs_polling()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.state.diff.as_ref().is_some_and(|d| d.loader.is_loading()) {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // Background information: check back slowly, so an idle UI (and a
        // test's `run()`) is not kept busy while `git status` runs.
        if self.state.changes.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let now = ctx.input(|i| i.time);
        self.follow_git_state(ctx, now);
        let changes_due = self.state.changes.is_due(now, self.git_watcher.is_some());
        if changes_due && !self.state.changes.is_loading() {
            workspace::refresh_working_tree_changes(&mut self.state, now);
        }
        drop(part);
        // The indexer's requests carry no context to wake the UI: check back
        // while answers are on their way.
        let part = crate::probe::scope("sync_card_rows");
        self.sync_card_rows();
        self.follow_level_shape();
        drop(part);
        if self.state.deps.is_waiting() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        } else if std::mem::take(&mut self.layout_when_indexed) {
            self.apply_layout();
            self.state.pending_fit = true;
        } else if self.state.layout_dirty && self.state.layout_settings.auto_layout {
            // Auto Layout: files were opened or removed and their edges are in.
            workspace::apply_layout_keeping_selection(&mut self.state);
        }

        if self.state.loaded_dir.is_some() && self.file_tree.is_none() {
            if let Some(ref dir) = self.state.loaded_dir {
                match self.load_tree(dir) {
                    Ok(tree) => self.file_tree = Some(tree),
                    Err(e) => tracing::error!(error = %e, "folder not loaded"),
                }
            }
        }

        let part = crate::probe::scope("toolbar");
        egui::TopBottomPanel::top("toolbar")
            .exact_height(ui::toolbar::TOOLBAR_HEIGHT)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(self.state.theme.chrome_bg))
            .show(ctx, |ui| {
                ui::toolbar::draw_toolbar(ui, &mut self.state);
            });
        drop(part);

        if !self.state.sidebars_hidden {
            let part = crate::probe::scope("sidebar left");
            ui::sidebar_left::draw_sidebar_left(ctx, &mut self.state, &mut self.file_tree);
            drop(part);
            let _part = crate::probe::scope("sidebar right");
            ui::sidebar_right::draw_sidebar_right(ctx, &mut self.state);
        }

        let part = crate::probe::scope("trace tray");
        // The tray floats over the canvas: the room the panels left, less
        // the margin the canvas keeps under it.
        let mut canvas = ctx.available_rect();
        canvas.max.y -= CANVAS_MARGIN_BOTTOM as f32;
        ui::trace_tray::draw(ctx, canvas, &mut self.state, &mut self.highlighter);
        drop(part);
        let part = crate::probe::scope("canvas");

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(self.state.theme.chrome_bg)
                    .inner_margin(egui::Margin { left: 0, right: 0, top: 0, bottom: CANVAS_MARGIN_BOTTOM }),
            )
            .show(ctx, |ui| {
                self.draw_canvas(ui);
            });

        drop(part);
        let part = crate::probe::scope("dialogs, toasts, palette");
        ui::settings_dialog::draw_settings(ctx, &mut self.state);
        ui::settings_dialog::draw_ignore_settings(ctx, &mut self.state);
        ui::settings_dialog::draw_command_proposals(ctx, &mut self.state);
        self.run_app_actions();
        ui::shortcuts_dialog::draw_shortcuts(ctx, &mut self.state.show_shortcuts);
        ui::docs_dialog::draw(ctx, &mut self.state);
        ui::github_dialog::draw(ctx, &mut self.state);
        ui::zoom_levels::draw(ctx, &mut self.state);
        ui::toast::draw(ctx, &mut self.state);
        crate::ui::feedback::draw_feedback(ctx, &mut self.state);
        crate::commands::draw_ui_highlight(ctx, &mut self.state);
        ui::diff_view::draw_diff_view(ctx, &mut self.state);
        if let Some(command) = ui::command_palette::draw_command_palette(ctx, &mut self.state) {
            self.execute_command(command);
        }

        if self.state.loaded_dir.is_none() {
            self.draw_welcome_screen(ctx);
        }

        drop(part);
        let _part = crate::probe::scope("save settings and pins");
        let now = ctx.input(|i| i.time);
        self.save_settings_if_changed(now);
        self.save_pins_if_changed(now);
        profiling::finish_frame!();
    }
}
