use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::canvas::minimap::Minimap;
use crate::cli::StartupOptions;
use crate::canvas::renderer::CanvasRenderer;
use crate::canvas::ghosts::{FILE_GHOST_HEIGHT, architecture_ghosts, package_ghosts};
use crate::canvas::{card_style, classic};
use crate::canvas::scope_palette::scope_palette;
use crate::canvas::semantic::{CanvasMode, CardArea, CodeRows, MIN_LABEL_PX, SemanticCache};
use crate::model::Hue;
use crate::edges::ports::{self, Port, PortKind, PortSide};
use crate::edges::renderer as edge_renderer;
use crate::fs::tree::TreeNode;
use crate::highlight::syntect_hl::Highlighter;
use crate::input;
use crate::nodes::file_node::{line_height, CODE_PADDING, CODE_PAD_X, GUTTER_RIGHT, HEADER_HEIGHT};
use crate::nodes::lod::{LodLevel, RenderMode};
use crate::nodes::selection::SelectedSymbol;
use crate::state::{AppState, Tool};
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
            layout_mode: CanvasMode::Classic,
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
        self.semantic_blocks.card_starting_at(id, line, &semantic_area(&self.state, node))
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

    /// Loads `dir` as the workspace, replacing whatever is on the canvas.
    #[tracing::instrument(level = "info", skip(self), fields(dir = %dir.display()))]
    pub fn open_folder(&mut self, dir: PathBuf) {
        workspace::clear_canvas(&mut self.state);
        // Asked again on the next frame, for the new folder.
        self.state.changes.reset();
        self.state.diff = None;
        self.state.folder_files_cache.replace(None);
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
        let layouts = self.layouts_dir();
        self.state.pins = crate::layout::pins::PinStore::for_root(&dir, layouts);
        self.state.pins.set_shape(self.layout_mode.shape());
        self.state.loaded_dir = Some(dir);
        // The files that were open in this project, the camera and the level.
        if self.state.settings.restore_session {
            workspace::restore_session(&mut self.state);
        }
    }

    /// The Workspace tree of `dir`: without the ignored paths, unless
    /// Workspace › Show ignored files is on.
    fn load_tree(&self, dir: &std::path::Path) -> std::io::Result<TreeNode> {
        let ignore = if self.state.settings.show_ignored {
            crate::fs::ignore::IgnoreSet::default()
        } else {
            self.state.ignore_set()
        };
        crate::fs::loader::load_directory_filtered(dir, dir, self.state.settings.show_dot_folders, &ignore)
    }

    /// Starts the Git state watcher once Git has said where the repository
    /// is, and turns what it sees into a debounced refresh of the Changes.
    fn follow_git_state(&mut self, ctx: &egui::Context, now: f64) {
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
    fn follow_github(&mut self) {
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
    fn follow_disk(&mut self) {
        let Some(watcher) = &mut self.watcher else { return };
        let ignore = if self.state.settings.show_ignored {
            crate::fs::ignore::IgnoreSet::default()
        } else {
            self.state.ignore_set()
        };
        let batch = watcher.poll_changes(self.state.settings.show_dot_folders, &ignore);
        if batch.is_empty() {
            return;
        }
        self.state.reach.disk_changed_at(&batch);
        let applied = workspace::apply_fs_changes(&mut self.state, &batch);
        for path in &applied.reloaded {
            self.highlighter.invalidate(path);
        }
        if (applied.tree_stale || batch.rules_changed)
            && let Some(dir) = self.state.loaded_dir.clone()
            && let Ok(mut tree) = self.load_tree(&dir)
        {
            if let Some(old) = &self.file_tree {
                tree.copy_expanded_from(old);
            }
            self.file_tree = Some(tree);
        }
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

    /// What commands asked of the shell: the native folder dialog.
    fn run_app_actions(&mut self) {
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
                    if let Some(dir) = self.state.loaded_dir.clone()
                        && let Ok(mut tree) = self.load_tree(&dir)
                    {
                        if let Some(old) = &self.file_tree {
                            tree.copy_expanded_from(old);
                        }
                        self.file_tree = Some(tree);
                    }
                }
                crate::commands::AppAction::CloseFolder => {
                    workspace::clear_canvas(&mut self.state);
                    self.state.changes.reset();
                    self.state.diff = None;
                    self.state.folder_files_cache.replace(None);
                    self.state.loaded_dir = None;
                    self.file_tree = None;
                    self.watcher = None;
                    self.git_watcher = None;
                }
            }
        }
    }

    /// Settings → Viewport Details and Activity Indicator.
    fn draw_canvas_overlays(&self, painter: &egui::Painter, canvas_rect: egui::Rect) {
        let theme = &self.state.theme;
        let font = egui::FontId::monospace(10.5);
        if self.state.settings.show_viewport_details {
            let vp = &self.state.viewport;
            let text = format!("{:.3}x  L{}  {:.0},{:.0}", vp.zoom, LodLevel::from_zoom(vp.zoom).number(), -vp.offset.x, -vp.offset.y);
            let room = self.state.above_tray(canvas_rect, canvas_rect.left(), canvas_rect.left() + 220.0);
            painter.text(
                room.left_bottom() + egui::vec2(12.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                text,
                font.clone(),
                theme.text_muted,
            );
        }
        if self.state.settings.show_activity_indicator {
            let loading = self.state.loaded_dir.as_deref().and_then(|root| self.state.lsp.manager.loading_message(root));
            if loading.is_some() {
                self.repaint.request_repaint_after(std::time::Duration::from_millis(250));
            }
            let busy = if let Some(text) = loading.as_deref() {
                Some(text)
            } else if self.state.deps.is_waiting() {
                Some("Analyzing dependencies with the language servers…")
            } else if self.state.changes.is_loading() {
                Some("Reading Git changes…")
            } else {
                None
            };
            if let Some(text) = busy {
                let middle = canvas_rect.center().x;
                let room = self.state.above_tray(canvas_rect, middle - 200.0, middle + 200.0);
                painter.text(
                    room.center_bottom() + egui::vec2(0.0, -10.0),
                    egui::Align2::CENTER_BOTTOM,
                    text,
                    font,
                    theme.text_secondary,
                );
            }
        }
    }

    fn apply_layout(&mut self) {
        self.sync_card_rows();
        let input = self.state.layout_input();
        crate::layout::hierarchical::apply_layout(
            &mut self.state.node_store,
            &self.state.edge_store,
            &input,
        );
        self.state.layout_dirty = false;
    }

    fn draw_canvas(&mut self, ui: &mut egui::Ui) {
        let previous_mode = self.state.canvas_mode();
        let canvas_rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(canvas_rect, egui::Sense::click_and_drag());
        // Commands under the pointer (F, Shift+E, Ctrl+R…) read these.
        self.state.canvas_rect = canvas_rect;
        // A file or folder dragged from the Workspace tree and dropped here.
        if let Some(drag) = response.dnd_release_payload::<ui::sidebar_left::TreeDrag>() {
            if drag.0.is_dir() {
                workspace::open_folder_on_canvas(&mut self.state, &drag.0);
            } else {
                workspace::open_file(&mut self.state, &drag.0);
            }
        }
        // The trace tray floats over the canvas: under it the pointer is the
        // tray's, so nothing of the canvas is hovered, scrolled or zoomed.
        let under_tray = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| self.state.under_tray(at));
        self.state.hover_screen = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas_rect.contains(*p) && !under_tray);

        if std::mem::take(&mut self.state.pending_fit)
            && let Some(world_rect) = input::compute_nodes_bounding_rect(&self.state)
        {
            self.state.viewport.fit_to_rect(world_rect, canvas_rect);
        }

        if let Some(world) = self.state.pending_focus.take() {
            // Jump to a reference: readable text (unless Keep Zoom), centered
            // on its line, gliding there with Smooth Transition.
            let mode = self.state.canvas_mode();
            let keep_zoom = self.state.settings.lsp.keep_zoom;
            let smooth_transition = self.state.settings.lsp.smooth_transition;
            if !keep_zoom && (LodLevel::from_zoom(self.state.viewport.zoom) != LodLevel::L1
                || !matches!(mode, CanvasMode::Classic | CanvasMode::Code)) {
                self.state.viewport.zoom = 1.0;
                self.state.viewport.target_zoom = 1.0;
                // Following a reference is reading code: show the Code level.
                if mode != CanvasMode::Classic {
                    self.state.settings.canvas_mode = CanvasMode::Code;
                }
            }
            let world = self.project_focus(world);
            let vp = &mut self.state.viewport;
            vp.zoom_center = None;
            let target = canvas_rect.center().to_vec2() / vp.zoom - world.to_vec2();
            if smooth_transition {
                vp.pan_target = Some(target);
            } else {
                vp.pan_target = None;
                vp.offset = target;
            }
        }

        self.state
            .viewport
            .handle_input(
                &response,
                if under_tray { egui::Rect::NOTHING } else { canvas_rect },
                self.state.space_held || self.state.active_tool == crate::state::Tool::Move,
            );

        let dt = ui.input(|i| i.stable_dt);
        let animating = self
            .state
            .viewport
            .animate(dt, self.state.settings.smooth_zoom);
        // The toolbar was already drawn this frame; refresh its active
        // button even when the zoom snapped without animation.
        if animating || previous_mode != self.state.canvas_mode() {
            ui.ctx().request_repaint();
        }

        let painter = ui.painter_at(canvas_rect);

        let part = crate::probe::scope("canvas: background");
        CanvasRenderer::draw_background(
            &painter,
            &self.state.viewport,
            canvas_rect,
            self.state.look(),
            self.state.settings.show_grid || self.state.canvas_mode() != CanvasMode::Classic,
        );

        drop(part);
        // What the Changes panel compares marks the cards that changed.
        let part = crate::probe::scope("canvas: structure marks");
        self.changed_cards = ui::structure_panel::marks(&mut self.state);
        drop(part);
        let part = crate::probe::scope("canvas: folder_view");
        self.state.node_store.view = crate::folder_actions::folder_view(&self.state);
        drop(part);
        profiling::scope!("folder bounds and hidden sets");
        let part = crate::probe::scope("canvas: update_folder_bounds");
        self.update_folder_bounds();
        drop(part);
        let part = crate::probe::scope("canvas: folder visibility");
        let zoom_collapsed = self.semantic_folder_visibility();
        self.state.node_store.view.zoom_collapsed = zoom_collapsed;
        drop(part);
        let part = crate::probe::scope("canvas: refresh_hidden");
        self.state.node_store.refresh_hidden();
        drop(part);
        let part = crate::probe::scope("canvas: prepare_semantic_blocks");
        self.prepare_semantic_blocks(canvas_rect);
        drop(part);
        let part = crate::probe::scope("canvas: hover");
        self.update_canvas_symbol_hover(ui, &response);
        self.update_hover_bar(ui);
        drop(part);
        let part = crate::probe::scope("canvas: draw_folder_nodes");
        self.draw_folder_nodes(&painter);
        drop(part);
        let part = crate::probe::scope("canvas: ports");
        let visibility = crate::edges::edge_store::EdgeVisibility::new(
            &self.state.node_store, &self.state.edge_style,
        );
        let ports = self.collect_ports(&visibility, canvas_rect);
        drop(part);
        // The web of dependencies lies below the nodes; the selection's edges
        // and highlighted backwards edges are drawn over them.
        // Which edges are drawn at all is worked out once for both layers.
        let part = crate::probe::scope("canvas: edge candidates");
        let candidates = edge_renderer::candidates(
            &self.state.edge_store,
            &self.state.node_store,
            &self.state.edge_style,
            &self.state.selection,
            (self.state.settings.node_width, self.state.settings.font_size),
            &visibility,
        );
        drop(part);
        let part = crate::probe::scope("canvas: draw_edges below");
        let below = self.draw_edges(&painter, &candidates, edge_renderer::EdgeLayer::Below);
        drop(part);
        let part = crate::probe::scope("canvas: draw_file_nodes");
        self.draw_file_nodes(&painter, canvas_rect, &ports);
        drop(part);
        let part = crate::probe::scope("canvas: draw_edges above");
        let above = self.draw_edges(&painter, &candidates, edge_renderer::EdgeLayer::Above);
        drop(part);
        let part = crate::probe::scope("canvas: hull, ports, pins, tags, legend");
        self.hovered_wire = above.or(below);
        self.draw_overlay_hull(&painter);
        self.draw_ports(&painter, canvas_rect, &ports);
        // Token edges and, zoomed out, a name pill on every pinned token.
        let pills = self.state.viewport.zoom < crate::nodes::lod::THRESHOLDS[0];
        ui::pin_overlay::paint_connections(&painter, self.state.lsp.pins.pins(), &self.pin_marks, pills);
        self.draw_out_of_view_tags(ui, &painter, canvas_rect);
        if self.state.canvas_mode() != CanvasMode::Classic {
            // At the bottom left; above the trace tray when the tray reaches there.
            let room = self.state.above_tray(canvas_rect, canvas_rect.left(), canvas_rect.left() + ui::legend::WIDTH);
            ui::legend::draw(ui, room, &self.state.theme, &mut self.state.legend_open);
        }

        drop(part);
        let _part = crate::probe::scope("canvas: minimap and overlays");
        if self.state.settings.show_minimap {
            let node_rects = self.collect_node_rects();
            let frames = self.minimap_folder_frames();
            let style = &self.state.look().minimap;
            let room = self.minimap_room(canvas_rect);
            if let Some(world) = self.minimap.draw(ui, &self.state.viewport, style, &node_rects, &frames, room) {
                let vp = &mut self.state.viewport;
                vp.offset = canvas_rect.center().to_vec2() / vp.zoom - world.to_vec2();
                vp.pan_target = None;
            }
        }
        self.draw_canvas_overlays(&painter, canvas_rect);

        // v2 frames the canvas in a thin rounded outline.
        painter.rect_stroke(
            canvas_rect,
            10.0,
            egui::Stroke::new(1.0_f32, self.state.theme.canvas_frame_border),
            egui::StrokeKind::Inside,
        );

        let mut drilled = false;
        if response.double_clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            // Double-click a folder's label band or collapsed box: toggle it.
            let world_pos = self.state.viewport.screen_to_world(pos);
            let mode = self.state.canvas_mode();
            let store = &self.state.node_store;
            let width = self.state.settings.node_width;
            let font = self.state.settings.font_size;
            let can_drill = match mode {
                CanvasMode::Architecture => store.folder_at_position(world_pos).is_some(),
                CanvasMode::Package | CanvasMode::Module => store.node_at_position(world_pos, width, font).is_some(),
                _ => false,
            };
            if can_drill && let Some(next) = mode.more_detail() {
                crate::workspace::set_detail_level(&mut self.state, next, Some(pos));
                ui.ctx().request_repaint();
                drilled = true;
            } else if let Some(folder) = store.folder_at_position(world_pos) {
                crate::folder_actions::toggle_folder(&mut self.state, folder);
            }
        }

        if response.clicked() && !drilled {
            if let Some(pos) = response.interact_pointer_pos() {
                let world_pos = self.state.viewport.screen_to_world(pos);
                if let Some(id) = self.state.node_store.node_at_position(
                    world_pos,
                    self.state.settings.node_width,
                    self.state.settings.font_size,
                ) {
                    let additive = ui.input(|i| i.modifiers.shift);
                    if self.marker_hit(id, world_pos) {
                        // The "Long file" row: show the rest of the file.
                        workspace::expand_file(&mut self.state, id);
                        self.state.selection.select(id);
                    } else if let Some(symbol) = self.pick_canvas_symbol(&painter, id, pos) {
                        let name = symbol.name_span;
                        self.state.selection.select_symbol(id, symbol, additive);
                        // The click also pins the symbol: the language server
                        // answers with its whole graph.
                        ui::symbol_pins::pin(Some(ui.ctx()), &mut self.state, id, name.line, name.start_byte, additive);
                    } else {
                        if additive {
                            self.state.selection.toggle(id);
                        } else {
                            self.state.selection.select(id);
                        }
                        // A click in a region of code (a body, an initializer,
                        // call arguments) maps to a token inside or around it.
                        if let Some((line, byte)) = self.mapped_token(id, world_pos) {
                            ui::symbol_pins::pin(Some(ui.ctx()), &mut self.state, id, line, byte, additive);
                        }
                    }
                } else if let Some(wire) = self.hovered_wire {
                    // A wire, which runs over the folders: the two files it joins.
                    self.state.selection.select_all([wire.source_node, wire.target_node]);
                } else if let Some(id) = self.folder_block_at(world_pos) {
                    if ui.input(|i| i.modifiers.shift) {
                        self.state.selection.toggle(id);
                    } else {
                        self.state.selection.select(id);
                    }
                } else {
                    self.state.selection.clear();
                }
            }
        }

        // Only a plain left-drag moves the node; right-drag and Space+drag pan the view.
        let dragging_node = response.dragged_by(egui::PointerButton::Primary)
            && !self.state.space_held
            && self.state.active_tool == Tool::Select;
        if dragging_node && response.drag_started_by(egui::PointerButton::Primary) {
            let picked = ui.input(|i| i.pointer.press_origin()).and_then(|pos| {
                let world = self.state.viewport.screen_to_world(pos);
                self.state.node_store.node_at_position(
                    world, self.state.settings.node_width, self.state.settings.font_size,
                ).or_else(|| self.folder_block_at(world))
            });
            match picked {
                Some(id) => self.state.selection.select(id),
                None => self.state.selection.clear(),
            }
        }
        if dragging_node {
            if let Some(id) = self.state.selection.primary {
                let delta = response.drag_delta() / self.state.viewport.zoom;
                self.state.node_store.translate_node(id, delta);
                // Where the user drops it is where it stays.
                if delta != egui::Vec2::ZERO {
                    workspace::pin_moved(&mut self.state, id);
                }
            }
        }
    }

    fn folder_block_at(&self, world: egui::Pos2) -> Option<u64> {
        let store = &self.state.node_store;
        let id = store.folder_block_at_position(world)?;
        let settings = &self.state.settings.folders;
        (store.view_collapsed(id)
            || self.state.canvas_mode().is_overview()
            || (!settings.hide_folders && !(settings.merge_empty && is_pass_through(store, id))))
            .then_some(id)
    }

    fn semantic_folder_visibility(&mut self) -> std::collections::HashSet<u64> {
        let state = &mut self.state;
        let mode = state.canvas_mode();
        let store = &mut state.node_store;
        match mode {
            CanvasMode::Architecture => {
                store.view.revealed_files.clear();
                let root = state.loaded_dir.as_deref();
                store.folder_nodes.values().filter(|folder| {
                    let parent = store.folder_parent(folder.id).and_then(|id| store.get_folder(id));
                    root != Some(folder.path.as_path())
                        && parent.is_none_or(|p| root == Some(p.path.as_path()))
                }).map(|f| f.id).collect()
            }
            CanvasMode::Classic => crate::folder_actions::zoom_collapsed(state, state.viewport.zoom),
            _ => Default::default(),
        }
    }

    /// Reads how many rows the cards of each open file add to its source
    /// lines, and says whether a semantic level is on. The rows depend on the
    /// source only, so a layout keeps the same room for a file at every level
    /// and changing the level never moves a node. It runs before the frame's
    /// layout, so a file opened in the last frame is placed with its rows.
    /// Every open file is read, not only the ones in view, because a layout
    /// places them all; a wire then ends on the same card whether or not its
    /// file is in view.
    fn sync_card_rows(&mut self) {
        let shape = self.layout_mode.shape();
        let char_width = code_char_width(self.state.settings.font_size);
        self.semantic_blocks.prepare_all(self.state.node_store.file_nodes.values(), char_width);
        for node in self.state.node_store.file_nodes.values_mut() {
            node.flow = self.semantic_blocks.flow_size(node.id);
            node.shape = shape;
        }
    }

    /// When the level now lays the files out at another shape than the one
    /// they are laid out at (their cards at Module and Code, their source at
    /// the others), lays them out again at the new one with its pins, and
    /// puts the construct the user was looking at back where it was on
    /// screen. Inside one shape a chosen level only zooms.
    fn follow_level_shape(&mut self) {
        let mode = self.state.canvas_mode();
        let pending = self.state.pending_reframe.take();
        if mode.shape() == self.layout_mode.shape() {
            self.layout_mode = mode;
            if let Some(pending) = pending
                && let Some(zoom) = pending.zoom
            {
                // Around the pointer, else around the selected card.
                let selected = self.state.selection.symbols().first().map(|symbol| (symbol.node_id, symbol.span.start));
                let card = selected
                    .filter(|_| !pending.pointer)
                    .and_then(|(id, line)| self.anchor_point(id, Some(line)))
                    .map(|world| self.state.viewport.world_to_screen(world))
                    .filter(|at| self.state.canvas_rect.contains(*at));
                self.state.viewport.zoom_to(zoom, card.unwrap_or(pending.at));
            }
            return;
        }
        let center = if self.state.canvas_rect.is_positive() { self.state.canvas_rect.center() } else { egui::pos2(400.0, 300.0) };
        let reframe = pending.unwrap_or(crate::state::Reframe { at: center, zoom: None, from: self.layout_mode, pointer: false });
        // Read at the shape the files are drawn at now. Files that were just
        // opened (a restored session among them) have no place to keep yet:
        // the camera stays where it is.
        let fresh = self.state.layout_dirty || self.layout_when_indexed;
        let anchor = if fresh { None } else { self.level_anchor(reframe.at) };
        // Where it goes on the screen: where it is now, or the pointer when
        // the user drilled in at the pointer.
        let kept = anchor.and_then(|(id, line)| self.anchor_point(id, line)).map(|world| {
            let screen = self.state.viewport.world_to_screen(world);
            if self.state.canvas_rect.contains(screen) && !reframe.pointer { screen } else { reframe.at }
        });
        self.layout_mode = mode;
        workspace::apply_pins_of_shape(&mut self.state, mode.shape());
        self.apply_layout();
        let before = self.state.viewport.clone();
        let view = &mut self.state.viewport;
        let zoom = reframe.zoom.map_or(view.zoom, |zoom| zoom.clamp(crate::canvas::viewport::MIN_ZOOM, crate::canvas::viewport::MAX_ZOOM));
        (view.zoom, view.target_zoom, view.zoom_center, view.pan_target) = (zoom, zoom, None, None);
        match (anchor.and_then(|(id, line)| self.anchor_point(id, line)), kept) {
            (Some(world), Some(screen)) => self.state.viewport.offset = screen.to_vec2() / zoom - world.to_vec2(),
            _ => {
                self.state.viewport = before;
                if let Some(zoom) = reframe.zoom.filter(|_| !fresh) {
                    self.state.viewport.zoom_to(zoom, reframe.at);
                }
            }
        }
    }

    /// The file under `at` on the screen and the line of it there: the
    /// selected symbol's when it is in that file, else the card or the line
    /// under `at`. Read at the shape the files are laid out at.
    fn level_anchor(&self, at: egui::Pos2) -> Option<(u64, Option<usize>)> {
        let state = &self.state;
        let world = state.viewport.screen_to_world(at);
        let (width, font_size) = (state.settings.node_width, state.settings.font_size);
        let selected = state.selection.symbols().first().map(|symbol| (symbol.node_id, symbol.span.start));
        let under = state
            .node_store
            .file_nodes
            .values()
            .filter(|node| !state.node_store.view.hidden_files.contains(&node.id) && node.world_rect(width, font_size).contains(world))
            .min_by(|a, b| a.id.cmp(&b.id));
        // With nothing under the point, the file in view nearest to it.
        let visible = state.viewport.visible_world_rect(state.canvas_rect);
        let nearest = || {
            state
                .node_store
                .file_nodes
                .values()
                .filter(|node| !state.node_store.view.hidden_files.contains(&node.id))
                .map(|node| (node.world_rect(width, font_size), node.id))
                .filter(|(rect, _)| rect.intersects(visible))
                .min_by(|a, b| a.0.distance_sq_to_pos(world).total_cmp(&b.0.distance_sq_to_pos(world)).then(a.1.cmp(&b.1)))
                .map(|(_, id)| (id, None))
        };
        let Some(node) = under else {
            return selected.map(|(id, line)| (id, Some(line))).or_else(nearest);
        };
        if let Some((id, line)) = selected.filter(|(id, _)| *id == node.id) {
            return Some((id, Some(line)));
        }
        let line = if node.cards().is_some() {
            self.semantic_blocks.card_at(node.id, at, &semantic_area(state, node)).map(|(symbol, _)| symbol.span.start)
        } else {
            let first = node.position.y + HEADER_HEIGHT + CODE_PADDING;
            let row = ((world.y - first) / line_height(font_size)).floor();
            (row >= 0.0 && (row as usize) < node.code_lines()).then_some(row as usize)
        };
        Some((node.id, line))
    }

    /// Where on the world line `line` of file `id` starts as it is drawn
    /// now: the top left of its card when the file is drawn as its cards,
    /// the left of its row when it is drawn as its source, the top left of
    /// the file without a line.
    fn anchor_point(&self, id: u64, line: Option<usize>) -> Option<egui::Pos2> {
        let state = &self.state;
        let node = state.node_store.get_file(id)?;
        let (width, font_size) = (state.settings.node_width, state.settings.font_size);
        let rect = node.world_rect(width, font_size);
        let Some(line) = line else { return Some(rect.left_top()) };
        if node.cards().is_some() {
            let area = semantic_area(state, node);
            let card = self.semantic_blocks.card_starting_at(id, line, &area).or_else(|| self.semantic_blocks.tile_for_line(id, line, &area));
            return Some(card.map_or(rect.left_top(), |card| state.viewport.screen_to_world(card.left_top())));
        }
        let y = node.line_anchor_y(line, font_size).map_or(rect.top(), |y| y - line_height(font_size) * 0.5);
        Some(egui::pos2(rect.left(), y))
    }

    fn prepare_semantic_blocks(&mut self, canvas_rect: egui::Rect) {
        let state = &self.state;
        let store = &state.node_store;
        self.semantic_blocks.retain(|id| store.get_file(id).is_some());
        if !matches!(state.canvas_mode(), CanvasMode::Package | CanvasMode::Module | CanvasMode::Code) {
            return;
        }
        let visible = state.viewport.visible_world_rect(canvas_rect);
        for node in store.file_nodes.values().filter(|node| {
            !store.view.hidden_files.contains(&node.id)
                && (node.world_rect(state.settings.node_width, state.settings.font_size).intersects(visible)
                    || ui::pin_overlay::touches(state.lsp.pins.pins(), &node.path))
        }) {
            self.semantic_blocks.prepare(node, code_char_width(state.settings.font_size));
        }
    }

    fn project_focus(&mut self, fallback: egui::Pos2) -> egui::Pos2 {
        if self.state.canvas_mode() != CanvasMode::Code {
            return fallback;
        }
        let Some(target) = self.state.lsp.target else { return fallback };
        let Some(node) = self.state.node_store.get_file(target.node_id) else { return fallback };
        let settings = &self.state.settings;
        self.semantic_blocks.prepare(node, code_char_width(settings.font_size));
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        if rows.projected.is_none() {
            return fallback;
        }
        rows.row(target.start_line.min(node.visible_lines().saturating_sub(1)))
            .map_or(fallback, |row| self.state.viewport.screen_to_world(row.center()))
    }

    fn module_cards(&self, id: u64) -> bool {
        self.state.canvas_mode() == CanvasMode::Module && self.semantic_blocks.has_blocks(id)
    }

    fn pick_canvas_symbol(&mut self, painter: &egui::Painter, id: u64, screen: egui::Pos2) -> Option<SelectedSymbol> {
        if self.state.canvas_mode().is_overview() {
            return None;
        }
        if !self.module_cards(id) && let Some(symbol) = self.symbol_at(painter, id, screen) {
            return Some(symbol);
        }
        if !matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code) {
            return None;
        }
        let node = self.state.node_store.get_file(id)?;
        self.semantic_blocks.symbol_at(id, screen, &semantic_area(&self.state, node))
    }

    /// Whether `world` is on the "Long file" row of the collapsed long file
    /// `node_id`.
    fn marker_hit(&self, node_id: u64, world: egui::Pos2) -> bool {
        if self.state.canvas_mode().is_overview() {
            return false;
        }
        let Some(node) = self.state.node_store.get_file(node_id) else { return false };
        if node.marker_row().is_none() {
            return false;
        }
        let line_h = line_height(self.state.settings.font_size);
        let top = node.position.y + HEADER_HEIGHT + CODE_PADDING + node.marker_offset() * line_h;
        (top..top + line_h).contains(&world.y)
    }

    /// Symbol Mapping for a click at `world` inside file node `node_id`: the
    /// `(line, byte column)` of the token the region maps to, if the click is
    /// in the code area.
    fn mapped_token(&self, node_id: u64, world: egui::Pos2) -> Option<(usize, usize)> {
        if self.state.canvas_mode().is_overview() || self.module_cards(node_id) {
            return None;
        }
        let node = self.state.node_store.get_file(node_id)?;
        let screen = self.state.viewport.world_to_screen(world);
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        let line = rows.line_at(screen)?;
        let origin = rows.text_origin(rows.row(line)?);
        let text = node.content.lines().nth(line)?;
        let columns = ((screen.x - origin.x) / code_char_width(self.state.settings.font_size * self.state.viewport.zoom)).max(0.0) as usize;
        let byte = text.char_indices().nth(columns).map_or(text.len(), |(i, _)| i);
        let token = crate::analysis::symbol_mapping::map_click(&node.path, &node.content, line, byte)?;
        Some((token.line, token.start))
    }

    /// Pick only the exact name returned by LSP, measured with the same token
    /// spans and font as painting. Whitespace and keywords select the file.
    fn symbol_at(&mut self, painter: &egui::Painter, node_id: u64, screen: egui::Pos2) -> Option<SelectedSymbol> {
        let node = self.state.node_store.get_file(node_id)?;
        let zoom = self.state.viewport.zoom;
        let lod = LodLevel::from_zoom(zoom);
        if !lod.draws_code() {
            return None;
        }
        let font_size = self.state.settings.font_size;
        let look = self.state.look();
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        let line = rows.line_at(screen)?;
        let code_x = rows.text_origin(rows.row(line)?).x;
        let spans = self.highlighter.highlight_file(&node.path, &node.content).get(line)?;
        for occurrence in self.state.deps.symbol_occurrences(&node.path, line) {
            let (_, start, end) = occurrence.name_span;
            let Some((x0, x1)) = name_x_range(painter, lod, spans, start, end, font_size * zoom, look) else { continue };
            if screen.x < code_x + x0 || screen.x >= code_x + x1 { continue }
            let definition = self.state.node_store.file_nodes.values()
                .find(|n| n.path == occurrence.definition_path)?;
            let (line, start_byte, end_byte) = occurrence.definition_name_span;
            return Some(SelectedSymbol {
                node_id: definition.id,
                name_span: crate::edges::edge_store::NameSpan { line, start_byte, end_byte },
                span: crate::analysis::dependencies::LineSpan::of_range(occurrence.symbol.range),
                label: occurrence.symbol.kind.label().to_string(),
            });
        }
        None
    }

    /// Query On Hover over the canvas: the identifier under the pointer, once
    /// it has rested, is pinned as a preview (see `symbol_pins::update_hover`).
    fn update_canvas_symbol_hover(&mut self, ui: &egui::Ui, response: &egui::Response) {
        if !self.state.settings.lsp.query_on_hover || !response.hovered() {
            return;
        }
        let quiet = !ui.input(|i| i.pointer.any_down()) && !self.state.space_held;
        let token = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|_| quiet)
            .and_then(|screen| self.hover_token(screen));
        let now = ui.input(|i| i.time);
        if let Some(wait) = ui::symbol_pins::update_hover(Some(ui.ctx()), &mut self.state, token, now) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
    }

    /// The context bar over the block the pointer rests on (Module and Code
    /// levels): follows the pointer, draws the bar once it is due and carries
    /// out the button pressed.
    fn update_hover_bar(&mut self, ui: &egui::Ui) {
        use crate::ui::hover_bar::{self, BarAction};

        let ctx = ui.ctx();
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let viewport = &self.state.viewport;
        let steady = (viewport.zoom - viewport.target_zoom).abs() < 0.001 && viewport.pan_target.is_none();
        let quiet = !ctx.input(|i| i.pointer.any_down())
            && !self.state.space_held
            && steady
            && !self.state.show_command_palette;
        // On the canvas itself: not over a dialog or another panel. The bar's
        // own layer counts as the canvas, so the block under it keeps the bar.
        let over_canvas = pointer.is_some_and(|at| {
            self.state.canvas_rect.contains(at)
                && ctx.layer_id_at(at).is_none_or(|layer| {
                    layer == hover_bar::layer() || layer.order == egui::Order::Background
                })
        });
        let candidate = if matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code) && quiet && over_canvas {
            pointer.and_then(|screen| self.card_under(screen))
        } else {
            None
        };
        hover_bar::track(&mut self.state.hover_bar, candidate, pointer, now);
        if let Some(left) = hover_bar::wait_left(&self.state.hover_bar, now)
            && left > 0.0
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        let Some((action, target)) = hover_bar::show(ctx, &mut self.state, now) else { return };
        let id = target.symbol.node_id;
        let name = target.symbol.name_span;
        self.state.selection.select_symbol(id, target.symbol.clone(), false);
        ui::symbol_pins::pin(Some(ctx), &mut self.state, id, name.line, name.start_byte, false);
        match action {
            BarAction::Explore | BarAction::Callers => open_trace_on_symbol(&mut self.state, id, name.line, crate::trace::Direction::Callers),
            BarAction::Dependencies => open_trace_on_symbol(&mut self.state, id, name.line, crate::trace::Direction::Dependencies),
        }
        self.state.hover_bar = Default::default();
        ctx.request_repaint();
    }

    /// The named block of a file node under `screen`, with its card.
    fn card_under(&self, screen: egui::Pos2) -> Option<crate::state::HoverTarget> {
        let world = self.state.viewport.screen_to_world(screen);
        let id = self.state.node_store.node_at_position(world, self.state.settings.node_width, self.state.settings.font_size)?;
        let node = self.state.node_store.get_file(id)?;
        let (symbol, card) = self.semantic_blocks.card_at(id, screen, &semantic_area(&self.state, node))?;
        Some(crate::state::HoverTarget { symbol, card })
    }

    /// The identifier under `screen` in a file node's code: node, position
    /// and name. Only where code is drawn.
    fn hover_token(&self, screen: egui::Pos2) -> Option<(u64, crate::analysis::lsp::Position, String)> {
        let zoom = self.state.viewport.zoom;
        if self.state.canvas_mode().is_overview() || !LodLevel::from_zoom(zoom).draws_code() {
            return None;
        }
        let world = self.state.viewport.screen_to_world(screen);
        let id = self.state.node_store.node_at_position(world, self.state.settings.node_width, self.state.settings.font_size)?;
        if self.module_cards(id) {
            return None;
        }
        let node = self.state.node_store.get_file(id)?;
        let rows = code_rows(&self.state, &self.semantic_blocks, node);
        let line = rows.line_at(screen)?;
        let origin = rows.text_origin(rows.row(line)?);
        let text = node.content.lines().nth(line)?;
        let columns = ((screen.x - origin.x) / code_char_width(self.state.settings.font_size * zoom)).max(0.0) as usize;
        let (byte, c) = text.char_indices().nth(columns)?;
        if !(c.is_alphanumeric() || c == '_' || c == '$') {
            return None;
        }
        let name = ui::symbol_pins::word_at(text, byte);
        let start = text[..byte].rfind(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$')).map_or(0, |i| i + text[i..].chars().next().map_or(1, char::len_utf8));
        let position = crate::analysis::lsp::Position { line, character: crate::analysis::symbol_mapping::utf16_column(text, start) };
        Some((id, position, name))
    }

    fn draw_folder_nodes(&self, painter: &egui::Painter) {
        let store = &self.state.node_store;
        let settings = &self.state.settings.folders;
        let hidden = &store.view.hidden_folders;
        let zoom = self.state.viewport.zoom;
        let root = self.state.loaded_dir.clone().unwrap_or_default();
        let diff_color = crate::ui::tokens::tokens().diff_mod_hi;
        // Outer folders first, so their labels claim space before nested ones.
        // The depth of a folder is read from its path once, not at every
        // comparison of the sort and again for the fog.
        let mut by_depth: Vec<(usize, u64)> = store.folder_nodes.keys().map(|&id| (store.folder_depth(id, &root), id)).collect();
        by_depth.sort_unstable();
        let ids: Vec<u64> = by_depth.iter().map(|&(_, id)| id).collect();
        let look = self.state.look();
        let mode = self.state.canvas_mode();
        // Names are painted after every frame, so a nested frame never covers one.
        let mut labels: Vec<(egui::Rect, String, f32, egui::Color32)> = Vec::new();
        let mut titles: Vec<DirectoryTitle> = Vec::new();
        // The files under each folder drawn as a card, found once per frame
        // by walking up from each file, not by asking every file per card.
        let cards: std::collections::HashSet<u64> = ids
            .iter()
            .copied()
            .filter(|id| !hidden.contains(id) && (store.layout_collapsed(*id) || store.view.zoom_collapsed.contains(id)))
            .collect();
        let files_in = files_under_cards(store, &cards);
        let files_of = |id: u64| files_in.get(&id).map_or(&[][..], Vec::as_slice);
        // With the trace tray open, a folder card that holds nothing of the
        // trace is veiled as the files are.
        let traced_files = crate::trace::actions::on_canvas(&self.state).filter(|_| mode.is_overview()).map(|trace| trace.nodes());
        let veil = |card: egui::Rect, id: u64| {
            if traced_files.as_ref().is_some_and(|traced| !files_of(id).iter().any(|file| traced.contains(&file.id))) {
                crate::canvas::card_style::paint_veil(painter, self.state.viewport.world_to_screen_rect(card));
            }
        };
        // Architecture draws the directories inside a card too: outer first.
        let mut nested_in: std::collections::HashMap<u64, Vec<&crate::nodes::folder_node::FolderNode>> = Default::default();
        if mode == CanvasMode::Architecture {
            for &id in &ids {
                let mut above = store.folder_parent(id);
                while let Some(parent) = above {
                    if cards.contains(&parent) {
                        if let Some(folder) = store.get_folder(id) {
                            nested_in.entry(parent).or_default().push(folder);
                        }
                        break;
                    }
                    above = store.folder_parent(parent);
                }
            }
        }
        let nested_of = |id: u64| nested_in.get(&id).map_or(&[][..], Vec::as_slice);
        for (depth, id) in by_depth {
            if hidden.contains(&id) {
                continue;
            }
            let Some(folder) = store.get_folder(id) else { continue };
            if !folder.bounds.is_positive() {
                continue;
            }
            let changed = settings.diff_highlight
                && crate::folder_actions::folder_has_changes(&self.state, id);
            // Zoom Fog: deeper folders fade as the view zooms out.
            let fog = if settings.zoom_fog {
                let depth = depth.max(1) as i32;
                (zoom / 0.5).clamp(0.1, 1.0).powi(depth).max(0.08)
            } else {
                1.0
            };
            if store.layout_collapsed(id) {
                if let Some(card) = folder.collapsed_rect() {
                    self.draw_folder_card(painter, folder, card, files_of(id), nested_of(id), changed, diff_color, fog);
                    veil(card, id);
                }
                continue;
            }
            let screen_rect = self.state.viewport.world_to_screen_rect(folder.bounds);
            if !painter.clip_rect().intersects(screen_rect) {
                continue;
            }
            if store.view.zoom_collapsed.contains(&id) {
                self.draw_folder_card(painter, folder, folder.bounds, files_of(id), nested_of(id), changed, diff_color, fog);
                veil(folder.bounds, id);
                continue;
            }
            // Merge Empty Folders: a folder holding only one folder and no
            // file draws nothing; its child's label carries the path.
            // Hide Folders: no frame and no name (collapsed cards still show).
            if !self.state.canvas_mode().is_overview()
                && (settings.hide_folders || (settings.merge_empty && is_pass_through(store, id))) {
                continue;
            }
            let accent = changed.then_some(diff_color);
            let selected = self.state.selection.is_selected(id).then_some(look.selected_border);
            if look.classic {
                classic::folder_frame(painter, screen_rect, accent, selected, fog.max(0.35));
            } else {
                paint_directory_box(painter, screen_rect, zoom, accent, selected, fog.max(0.35));
            }
            if !settings.show_folder_names {
                continue;
            }
            let parts = if settings.merge_empty { merged_parts(store, id) } else { vec![folder.label.clone()] };
            let namespace = (settings.namespace_view != crate::namespaces::NamespaceView::Folders)
                .then(|| crate::namespaces::folder_namespace(store, id))
                .flatten();
            if !look.classic {
                // A level: the name is in a band inside the top of the box.
                let Some(band) = card_style::directory_band(screen_rect, zoom) else { continue };
                let Some(text) = crate::namespaces::folder_text(settings.namespace_view, &directory_path(&parts), namespace.as_deref()) else {
                    continue;
                };
                // Merge Overlapping Labels: a title that would cover an
                // earlier one joins it, as `crates/ › ignore/`.
                let reach = egui::Rect::from_min_size(band.min, egui::vec2(band.width().min(text.chars().count() as f32 * band.height() * 0.5 + 90.0), band.height()));
                if settings.merge_overlapping_labels
                    && let Some(existing) = titles.iter_mut().find(|title| title.reach.intersects(reach))
                {
                    existing.text.push_str(card_style::DIRECTORY_JOIN);
                    existing.text.push_str(&text);
                    continue;
                }
                titles.push(DirectoryTitle { band, reach, text, fade: fog });
                continue;
            }
            // Classic: the name is above the frame, in a size of the screen
            // with a floor that keeps it readable (decision-91).
            let label_px = classic::folder_label_px(zoom);
            let Some(text) = crate::namespaces::folder_text(settings.namespace_view, &parts.join("/"), namespace.as_deref()) else {
                continue;
            };
            let color = accent.unwrap_or(classic::FOLDER_NAME).gamma_multiply(fog);
            let galley_width = painter
                .layout_no_wrap(text.clone(), egui::FontId::proportional(label_px), color)
                .size()
                .x;
            let anchor = screen_rect.left_top() - egui::vec2(0.0, 3.0);
            let rect = egui::Rect::from_min_size(
                anchor - egui::vec2(0.0, label_px * 1.2),
                egui::vec2(galley_width, label_px * 1.2),
            );
            // Merge Overlapping Labels: a label that would cover an earlier
            // one joins it instead.
            if settings.merge_overlapping_labels
                && let Some(existing) = labels.iter_mut().find(|l| l.0.intersects(rect))
            {
                existing.1.push_str(" / ");
                existing.1.push_str(&text);
                continue;
            }
            labels.push((rect, text, label_px, color));
        }
        for (rect, text, px, color) in labels {
            painter.text(
                rect.left_bottom(),
                egui::Align2::LEFT_BOTTOM,
                text,
                egui::FontId::proportional(px),
                color,
            );
        }
        for title in titles {
            card_style::paint_directory_header(painter, title.band, zoom, &title.text, None, title.fade);
        }
    }

    /// A collapsed folder. At Classic a neutral card with its name and file
    /// count. At a level a directory box titled inside; at Architecture it
    /// also shows the directories inside it and a ghost for each file.
    #[allow(clippy::too_many_arguments)]
    fn draw_folder_card(
        &self,
        painter: &egui::Painter,
        folder: &crate::nodes::folder_node::FolderNode,
        world: egui::Rect,
        files: &[&crate::nodes::file_node::FileNode],
        nested: &[&crate::nodes::folder_node::FolderNode],
        changed: bool,
        diff_color: egui::Color32,
        fog: f32,
    ) {
        let look = self.state.look();
        let zoom = self.state.viewport.zoom;
        let screen_rect = self.state.viewport.world_to_screen_rect(world);
        if !painter.clip_rect().intersects(screen_rect) {
            return;
        }
        let accent = changed.then_some(diff_color);
        let selected = self.state.selection.is_selected(folder.id).then_some(look.selected_border);
        if look.classic {
            classic::folder_card(painter, screen_rect, zoom, classic::FolderCard { name: &folder.label, files: files.len(), accent, selected, fade: fog });
            return;
        }
        paint_directory_box(painter, screen_rect, zoom, accent, selected, fog.max(0.5));
        let collapsed = self.state.node_store.layout_collapsed(folder.id);
        let count = if files.len() == 1 { "1 file".to_owned() } else { format!("{} files", files.len()) };
        let note = if collapsed { format!("{count} · collapsed") } else { count };
        if let Some(band) = card_style::directory_band(screen_rect, zoom) {
            card_style::paint_directory_header(painter, band, zoom, &format!("{}/", folder.label), Some(&note), fog);
        }
        if self.state.canvas_mode() != CanvasMode::Architecture {
            return;
        }
        // Architecture: the directories inside the card, at their own boxes.
        let inside = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
        for dir in nested.iter().filter(|dir| dir.bounds.is_positive()) {
            let rect = self.state.viewport.world_to_screen_rect(dir.bounds);
            if rect.width() < 2.0 || rect.height() < 2.0 || !inside.clip_rect().intersects(rect) {
                continue;
            }
            paint_directory_box(&inside, rect, zoom, None, None, fog.max(0.5));
            if let Some(band) = card_style::directory_band(rect, zoom) {
                card_style::paint_directory_header(&inside, band, zoom, &format!("{}/", dir.label), None, fog);
            }
        }
        // A ghost for each file, where the file is, all of one height.
        let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
        let ghosts = architecture_ghosts(files.iter().map(|n| (n.file_name(), n.world_rect(width, font))), world, FILE_GHOST_HEIGHT);
        let file_colors = scope_palette(Hue::File);
        for ghost in &ghosts {
            let rect = self.state.viewport.world_to_screen_rect(ghost.rect);
            if rect.width() < 1.0 || rect.height() < 1.0 || !painter.clip_rect().intersects(rect) {
                continue;
            }
            painter.rect(
                rect,
                1.0,
                file_colors.bg.gamma_multiply(fog.max(0.5)),
                egui::Stroke::new((zoom * 8.0).clamp(0.5, 1.0), file_colors.border.gamma_multiply(fog.max(0.5))),
                egui::StrokeKind::Inside,
            );
            if rect.height() >= MIN_LABEL_PX + 3.0 && rect.width() >= 24.0 {
                // At a size that can be read, cut by the ghost when too long.
                let size = (rect.height() * 0.4).clamp(MIN_LABEL_PX, 13.0);
                painter.with_clip_rect(rect.intersect(painter.clip_rect())).text(
                    rect.left_top() + egui::vec2(3.0, 2.0),
                    egui::Align2::LEFT_TOP,
                    &ghost.label,
                    egui::FontId::proportional(size),
                    file_colors.color.gamma_multiply(fog.max(0.5)),
                );
            }
        }
    }

    fn update_folder_bounds(&mut self) {
        self.state.node_store.update_folder_bounds(
            self.state.settings.node_width,
            self.state.settings.font_size,
            self.state.layout_settings.folder_padding,
        );
    }

    /// Ports of this frame, or none while they are off or nodes are blocks.
    fn collect_ports(&self, visibility: &crate::edges::edge_store::EdgeVisibility, canvas_rect: egui::Rect) -> HashMap<u64, Vec<Port>> {
        let state = &self.state;
        if state.canvas_mode().is_overview() || state.canvas_mode() == CanvasMode::Module
            || !state.edge_style.show_ports
            || !LodLevel::from_zoom(state.viewport.zoom).draws_code()
        {
            return HashMap::new();
        }
        // Only a node in view draws its ports and their rows (`draw_ports`,
        // `draw_file_nodes`), and one hidden in a collapsed folder shows none.
        let (width, font) = (state.settings.node_width, state.settings.font_size);
        let visible_world = state.viewport.visible_world_rect(canvas_rect);
        let hidden = &state.node_store.view.hidden_files;
        let in_view: HashSet<u64> = state
            .node_store
            .file_nodes
            .values()
            .filter(|node| !hidden.contains(&node.id) && node.world_rect(width, font).intersects(visible_world))
            .map(|node| node.id)
            .collect();
        ports::collect_visible_ports(&state.edge_store, &state.node_store, &state.edge_style, &state.selection, (width, font), visibility, Some(&in_view))
    }

    /// Port circles on the node borders, over the edge ends they collect.
    fn draw_ports(
        &self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
        ports: &HashMap<u64, Vec<Port>>,
    ) {
        let viewport = &self.state.viewport;
        let font_size = self.state.settings.font_size;
        let radius = (line_height(font_size) * viewport.zoom * 0.3).clamp(2.5, 6.0);
        let visible_world = viewport.visible_world_rect(canvas_rect);
        for (id, node_ports) in ports {
            let Some(node) = self.state.node_store.get_file(*id) else { continue };
            let world_rect = node.world_rect(self.state.settings.node_width, font_size);
            if !world_rect.intersects(visible_world) {
                continue;
            }
            // The edge's connection marker takes the circle's place.
            if self.state.edge_style.show_connection_markers {
                continue;
            }
            let rows = code_rows(&self.state, &self.semantic_blocks, node);
            for port in node_ports {
                let Some(row) = rows.row(port.line) else { continue };
                let center = match port.side {
                    PortSide::Left => row.left_center(),
                    PortSide::Right => row.right_center(),
                };
                painter.circle(
                    center,
                    radius,
                    port_color(&self.state.edge_style, port),
                    egui::Stroke::new(1.5_f32, self.state.look().node_bg),
                );
            }
        }
    }

    fn draw_file_nodes(
        &mut self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
        ports: &HashMap<u64, Vec<Port>>,
    ) {
        profiling::function_scope!();
        let mut pin_marks: Vec<ui::pin_overlay::PinMark> = Vec::new();
        // Classic file names and sticky pills, painted over the nodes.
        let mut classic_names: Vec<(egui::Rect, String, f32)> = Vec::new();
        let mut classic_pills: Vec<(f32, String, f32)> = Vec::new();
        // The files with a result of the open Search panel: filled at L5.
        let search_hits = if LodLevel::from_zoom(self.state.viewport.zoom).semantic_fill() {
            self.state.search_hit_files()
        } else {
            Default::default()
        };
        // The tinted region under the pointer, zoomed out at Classic.
        let mut classic_region: Option<(u64, crate::ui::cst_panel::TintItem, egui::Rect)> = None;
        let zoom = self.state.viewport.zoom;
        let lod = LodLevel::from_zoom(zoom);
        let theme = &self.state.theme;
        let look = self.state.look();
        let node_width = self.state.settings.node_width;
        let font_size = self.state.settings.font_size;
        let visible_world = self.state.viewport.visible_world_rect(canvas_rect);
        let edge_spans = self.state.edge_store.focused_spans(&self.state.selection, &self.state.edge_style);
        let related = self.related_lines();
        let no_lines = HashSet::new();
        // The open trace says which cards are read; it comes before the selection.
        let on_canvas = crate::trace::actions::on_canvas(&self.state);
        // At the levels that draw no cards, a file with nothing of the trace
        // is veiled whole.
        let traced_files = on_canvas.as_ref().filter(|_| self.state.canvas_mode().is_overview()).map(|trace| trace.nodes());
        let trace = on_canvas.filter(|_| matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module | CanvasMode::Classic));

        let store = &self.state.node_store;
        let hidden_files = &store.view.hidden_files;
        for node in self.state.node_store.file_nodes.values() {
            let world_rect = node.world_rect(node_width, font_size);
            if hidden_files.contains(&node.id) {
                continue;
            }
            if !world_rect.intersects(visible_world) {
                // Off screen: no painting, but its pinned tokens still anchor
                // the edges that reach them from the visible ones.
                if matches!(self.state.canvas_mode(), CanvasMode::Classic | CanvasMode::Code)
                    && !self.state.lsp.pins.is_empty() && lod.draws_code() && !node.content.is_empty()
                {
                    ui::pin_overlay::paint_node(
                        None, self.state.lsp.pins.pins(), &node.path, &node.content,
                        &code_rows(&self.state, &self.semantic_blocks, node), code_char_width(font_size * zoom), &mut pin_marks,
                    );
                }
                continue;
            }

            let screen_rect = self.state.viewport.world_to_screen_rect(world_rect);
            let mode = self.state.canvas_mode();
            let module_cards = self.module_cards(node.id);
            let cards = matches!(mode, CanvasMode::Code | CanvasMode::Module) && self.semantic_blocks.has_blocks(node.id);
            let selected = self.state.selection.is_selected(node.id);
            let border_color = if selected { look.selected_border } else { look.node_border };
            let border_width: f32 = if selected { look.selected_stroke } else { look.node_stroke }.px(zoom);
            let rounding = look.node_rounding.px(zoom);

            // v2 Code Canvas style: no interior header bar; the file name
            // floats above the rectangle as a secondary label.
            let label_anchor = screen_rect.center_top() - egui::vec2(0.0, 4.0);
            let label_size = (font_size * zoom).clamp(10.0, 14.0);
            let names = &self.state.settings.files;
            // L1-L3 show the name, L4 fades it out (0.04 → 0.01), L5 hides it.
            let label_alpha = LodLevel::header_alpha(zoom);
            if mode.is_overview() {
                self.draw_semantic_file_card(painter, node, screen_rect, border_color, zoom);
                if traced_files.as_ref().is_some_and(|files| !files.contains(&node.id)) {
                    crate::canvas::card_style::paint_veil(painter, screen_rect);
                }
                continue;
            }
            if look.classic {
                // One size at every zoom, at the bottom of the top strip:
                // inside the node zoomed in, so it is painted after the nodes.
                if names.show_names && label_alpha > 0.0 {
                    classic_names.push((screen_rect, node.file_name().to_owned(), label_alpha));
                }
            } else if !cards && names.show_names && label_alpha > 0.0 {
                draw_fitted_label(
                    painter,
                    node.file_name(),
                    label_anchor,
                    egui::Align2::CENTER_BOTTOM,
                    screen_rect.width(),
                    label_size,
                    FILE_NAME_MIN_PX,
                    theme.text_secondary.gamma_multiply(label_alpha),
                );
            }

            // Sticky label: once the top of a node scrolls off, its name stays
            // on the canvas top as a pill while the node is still in view.
            // Skipped on nodes too narrow to hold a readable pill.
            if names.show_names
                && label_alpha > 0.0
                && screen_rect.width() >= 60.0
                && screen_rect.top() < canvas_rect.top() + 4.0
                && screen_rect.bottom() > canvas_rect.top() + 36.0
            {
                let x = clamp_or_mid(screen_rect.center().x, canvas_rect.left() + 60.0, canvas_rect.right() - 60.0);
                let x = clamp_or_mid(x, screen_rect.left() + 30.0, screen_rect.right() - 30.0);
                if look.classic {
                    classic_pills.push((x, node.file_name().to_owned(), label_alpha));
                } else {
                    let galley = painter.layout_no_wrap(
                        node.file_name().to_string(),
                        egui::FontId::proportional(12.0),
                        theme.text_primary.gamma_multiply(label_alpha),
                    );
                    let size = galley.size() + egui::vec2(16.0, 6.0);
                    let pill = egui::Rect::from_center_size(egui::pos2(x, canvas_rect.top() + 6.0 + size.y * 0.5), size);
                    painter.rect_filled(pill, size.y * 0.5, theme.control_bg.gamma_multiply(label_alpha));
                    painter.rect_stroke(pill, size.y * 0.5, egui::Stroke::new(1.0_f32, theme.node_border), egui::StrokeKind::Inside);
                    painter.galley(pill.min + egui::vec2(8.0, 3.0), galley, theme.text_primary);
                }
            }

            if !lod.draws_code() && !cards {
                // Far away: solid block only — the floating label above is the
                // name. L5 fills the whole node with the semantic color:
                // selection or diff.
                let fill = if !lod.semantic_fill() {
                    look.node_bg
                } else if selected {
                    semantic_selected()
                } else if self.state.changes.is_changed(&node.path) {
                    semantic_diff()
                } else if search_hits.contains(&node.path) {
                    semantic_found()
                } else {
                    look.node_bg
                };
                painter.rect_filled(screen_rect, rounding, fill);
                painter.rect_stroke(
                    screen_rect,
                    rounding,
                    egui::Stroke::new(border_width, border_color),
                    egui::StrokeKind::Outside,
                );
                // The CST tint is the node's embedded minimap from L3 on.
                if self.state.settings.cst.show_canvas
                    && lod.cst_base_alpha() > 0.0
                    && !node.content.is_empty()
                {
                    let origin = egui::pos2(
                        screen_rect.left() + CODE_PAD_X * zoom,
                        screen_rect.top() + (HEADER_HEIGHT + CODE_PADDING) * zoom,
                    );
                    let clip = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
                    let items = self.state.cst.tint_items(&self.state.node_store, node.id, &self.state.settings.cst);
                    let (line_h, char_w) = (line_height(font_size) * zoom, code_char_width(font_size * zoom));
                    let pointer = self.state.hover_screen.filter(|_| look.classic);
                    if let Some((index, rect)) = paint_cst_tint(&clip, items, &self.state.settings.cst, lod, origin, line_h, char_w, pointer) {
                        classic_region = Some((node.id, items[index].clone(), rect.intersect(screen_rect)));
                    }
                }
                continue;
            }

            painter.rect_filled(screen_rect, rounding, look.node_bg);
            painter.rect_stroke(
                screen_rect,
                rounding,
                egui::Stroke::new(border_width, border_color),
                egui::StrokeKind::Outside,
            );
            if cards {
                // The folded corner of a file card.
                crate::canvas::card_style::paint_file_fold(painter, screen_rect, zoom, crate::canvas::scope_palette::file_fold());
            }

            // Reserve the top of the body as padding (where the header bar used to sit),
            // so code lines line up with the edge anchors driven by HEADER_HEIGHT.
            let header_rect = egui::Rect::from_min_size(
                screen_rect.left_top(),
                egui::vec2(screen_rect.width(), HEADER_HEIGHT * zoom),
            );
            if cards && names.show_names && header_rect.height() >= MIN_LABEL_PX + 2.0 {
                let header = painter.with_clip_rect(header_rect.intersect(painter.clip_rect()));
                header.rect_filled(header_rect, 0.0, scope_palette(Hue::File).well);
                let title = crate::ui::tokens::LevelGeometry::for_mode(mode).file_title_px(zoom, MIN_LABEL_PX);
                crate::canvas::card_style::paint_file_header(&header, header_rect, title, zoom, node.file_name());
            }

            if node.content.is_empty() {
                continue;
            }

            let code_origin = egui::pos2(
                screen_rect.left() + CODE_PAD_X * zoom,
                header_rect.bottom() + CODE_PADDING * zoom,
            );
            let line_h = line_height(font_size) * zoom;
            let code_clip = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
            if cards {
                let pointer = self.state.hover_screen.filter(|at| screen_rect.contains(*at));
                let traced_lines = trace.as_ref().map(|trace| trace.lines_of(node.id));
                let changed = self.changed_cards.get(&node.id);
                // An exact isolation veils what did not change in the files it keeps.
                let changed_lines: Option<HashSet<usize>> = (self.state.structure.isolate == ui::structure_panel::Isolate::Exact)
                    .then(|| changed.map(|lines| lines.keys().copied().collect()).unwrap_or_default());
                let marks = match &trace {
                    Some(trace) => crate::canvas::semantic::CardMarks {
                        related: traced_lines.as_ref(),
                        traced: trace.primary.filter(|mark| mark.node == node.id && mark.lines.is_some()).map(|mark| mark.decl_line),
                        focused: trace.focus.filter(|mark| mark.node == node.id).map(|mark| mark.decl_line),
                        changed,
                    },
                    None => crate::canvas::semantic::CardMarks {
                        related: related.as_ref().map(|lines| lines.get(&node.id).unwrap_or(&no_lines)).or(changed_lines.as_ref()),
                        changed,
                        ..Default::default()
                    },
                };
                self.semantic_blocks.paint(&code_clip, node.id, semantic_area(&self.state, node), self.state.selection.symbols(), pointer, marks);
            }
            if module_cards {
                if node.marker_row().is_some() {
                    paint_long_file_marker(&code_clip, node, screen_rect, code_origin.y + node.marker_offset() * line_h, line_h, font_size * zoom, theme);
                }
                continue;
            }
            let lines = if lod.draws_code() {
                let highlighted = self.highlighter.highlight_file(&node.path, &node.content);
                &highlighted[..highlighted.len().min(node.code_lines())]
            } else {
                &[]
            };

            // Base tint of the CST by role, from L2 down (L1 only paints what
            // is hovered or selected).
            if !cards && self.state.settings.cst.show_canvas && lod.cst_base_alpha() > 0.0 {
                let char_w = code_char_width(font_size * zoom);
                let items = self.state.cst.tint_items(&self.state.node_store, node.id, &self.state.settings.cst);
                let pointer = self.state.hover_screen.filter(|_| look.classic);
                if let Some((index, rect)) = paint_cst_tint(&code_clip, items, &self.state.settings.cst, lod, code_origin, line_h, char_w, pointer) {
                    classic_region = Some((node.id, items[index].clone(), rect.intersect(screen_rect)));
                }
            }

            // Under the code text: the statements joined by the edges of the
            // selected nodes, the lines of the CST or LSP row under the
            // pointer, and the line of the last reference jumped to.
            let lsp_target = self
                .state
                .lsp
                .target
                .filter(|t| self.state.selection.primary == Some(t.node_id));
            let rows = code_rows(&self.state, &self.semantic_blocks, node);

            // Port rows: a band across each connected line, in the port's
            // import/symbol color, brighter when it carries the selection.
            for port in ports.get(&node.id).into_iter().flatten() {
                if let Some(rect) = rows.row(port.line) {
                    paint_endpoint_rect(&code_clip, rect, port.side, port.emphasized);
                }
            }

            // Edge highlights: block + left border + optional name highlight.
            if let Some(highlights) = edge_spans.get(&node.id) {
                for hl in highlights {
                    let color = self.state.edge_style.kind_color(&hl.label);
                    rows.each_range(hl.span.start, hl.span.end, |rect| {
                        code_clip.rect_filled(rect, 0.0, color.gamma_multiply(0.07));
                        let border = egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(2.0 * zoom, rect.height()),
                        );
                        code_clip.rect_filled(border, 0.0, color.gamma_multiply(0.85));
                    });
                    let name_x = hl.name_span.filter(|ns| ns.line < node.visible_lines()).and_then(|ns| {
                        let spans = lines.get(ns.line)?;
                        let x = name_x_range(&code_clip, lod, spans, ns.start_byte, ns.end_byte, font_size * zoom, look)?;
                        Some((ns.line, x))
                    });
                    if let Some((line, (x0, x1))) = name_x
                        && let Some(row) = rows.row(line) {
                        let origin = rows.text_origin(row);
                        let y = origin.y;
                        let name_rect = egui::Rect::from_min_max(
                            egui::pos2(origin.x + x0, y),
                            egui::pos2(origin.x + x1, y + line_h),
                        );
                        code_clip.rect_filled(name_rect.intersect(row), 1.5, color.gamma_multiply(0.30));
                    }
                }
            }

            // The call site the trace tray is on: a gold band on its line.
            if let Some((_, line)) = trace.as_ref().and_then(|trace| trace.site).filter(|site| site.0 == node.id)
                && let Some(rect) = rows.row(line)
            {
                // Gold is the trail's; a place read through a picked caller
                // or dependency is in the color of the relative focus.
                let tokens = crate::ui::tokens::tokens();
                let gold = if trace.as_ref().is_some_and(|trace| trace.relative) { tokens.relative } else { tokens.trace_gold };
                code_clip.rect_filled(rect, 0.0, gold.gamma_multiply(0.18));
                code_clip.rect_filled(egui::Rect::from_min_size(rect.left_top(), egui::vec2(3.0 * zoom, rect.height())), 0.0, gold);
                // The callout: a box over the name that is used there, and a
                // beam from it to the edge of the line the traced card is on
                // the side of, where the gold wire leaves.
                let callout = trace.as_ref().and_then(|trace| {
                    let (start, end) = trace.site_name?;
                    let (x0, x1) = name_x_range(&code_clip, lod, lines.get(line)?, start, end, font_size * zoom, look)?;
                    let origin = rows.text_origin(rect);
                    let pad = 2.0 * zoom;
                    let name = egui::Rect::from_min_max(egui::pos2(origin.x + x0 - pad, rect.top() + zoom), egui::pos2(origin.x + x1 + pad, rect.bottom() - zoom));
                    let look = if trace.relative { crate::ui::tokens::Callout::Relative } else { crate::ui::tokens::Callout::Focus };
                    let traced_right = trace.primary.and_then(|mark| store.get_file(mark.node)).is_some_and(|other| other.id != node.id && other.position.x > node.position.x);
                    Some((name, look, traced_right))
                });
                if let Some((name, look, traced_right)) = callout {
                    let (fill, stroke) = look.colors();
                    let stroke = egui::Stroke::new(1.0_f32.max(zoom), stroke);
                    code_clip.rect(name.intersect(rect), 2.0 * zoom, fill, stroke, egui::StrokeKind::Inside);
                    let y = name.center().y;
                    let (from, to) = if traced_right { (name.right(), rect.right()) } else { (name.left(), rect.left() + 3.0 * zoom) };
                    if (to - from).abs() > 1.0 {
                        code_clip.line_segment([egui::pos2(from, y), egui::pos2(to, y)], stroke);
                    }
                }
            }

            // File nodes › "Highlight top-level symbols".
            if let Some(ranges) = self.state.top_level_highlights.get(&node.id) {
                for &(start, end) in ranges {
                    rows.each_range(start, end, |rect| {
                        code_clip.rect_filled(rect, 0.0, theme.accent.gamma_multiply(0.08));
                        let border = egui::Rect::from_min_size(
                            rect.left_top(),
                            egui::vec2(2.0 * zoom, rect.height()),
                        );
                        code_clip.rect_filled(border, 0.0, theme.accent.gamma_multiply(0.7));
                    });
                }
            }

            // CST panel: the nodes at the selection's edge ends, outlined,
            // and a hovered row's ancestors (Single Hover Symbol off).
            let show_cst = self.state.settings.cst.show_canvas;
            if show_cst {
                for &(hover, color) in &self.state.cst.mapping_hover {
                    if hover.node_id != node.id {
                        continue;
                    }
                    rows.each_range(hover.start_line, hover.end_line, |rect| {
                        code_clip.rect_filled(rect, 0.0, color.gamma_multiply(0.25));
                    });
                }
                for &(start, end) in self.state.cst.edge_nodes.get(&node.id).map(Vec::as_slice).unwrap_or(&[]) {
                    rows.each_range(start, end, |rect| {
                        code_clip.rect_stroke(
                            rect.shrink(1.0),
                            2.0,
                            egui::Stroke::new(1.5_f32, CST_EDGE_NODE_COLOR.gamma_multiply(0.9)),
                            egui::StrokeKind::Inside,
                        );
                    });
                }
                if self.state.cst.hovered.is_some_and(|h| h.node_id == node.id) {
                    // The hovered row is level 0; its ancestors fade by nesting:
                    // [1, .5, .25, .12] of the hover tint.
                    let chain = &self.state.cst.hover_ancestors;
                    for (index, &(start, end)) in chain.iter().enumerate() {
                        let level = chain.len() - index;
                        let opacity = crate::analysis::cst_style::hover_nesting_opacity(level);
                        rows.each_range(start, end, |rect| {
                            code_clip.rect_filled(rect, 0.0, theme.selection.gamma_multiply(0.25 * opacity));
                        });
                    }
                }
            }

            // CST/LSP hover highlights and reference-jump target.
            let pointer_lines = [
                self.state.cst.hovered.filter(|_| show_cst).map(|h| (h.node_id, h.start_line, h.end_line, 0.25)),
                self.state.lsp.hovered.map(|h| (h.node_id, h.start_line, h.end_line, 0.25)),
                lsp_target.map(|t| (t.node_id, t.start_line, t.end_line, 0.4)),
            ];
            for (_, start, end, alpha) in pointer_lines.into_iter().flatten().filter(|h| h.0 == node.id) {
                rows.each_range(start, end, |rect| {
                    code_clip.rect_filled(rect, 0.0, theme.selection.gamma_multiply(alpha));
                });
            }

            // Pinned symbol graphs: blocks and name marks under the code.
            if !self.state.lsp.pins.is_empty() && lod.draws_code() {
                ui::pin_overlay::paint_node(
                    Some(&code_clip), self.state.lsp.pins.pins(), &node.path, &node.content,
                    &rows, code_char_width(font_size * zoom), &mut pin_marks,
                );
            }

            // The line under the pointer gets a band across its row. At
            // Classic the band is blue and the word under the pointer is
            // marked too, with Query On Hover on or off: nothing is asked of
            // a language server for it.
            if lod.render_mode() == RenderMode::Text
                && let Some(pointer) = self.state.hover_screen
                && screen_rect.contains(pointer)
                && let Some(line) = rows.line_at(pointer)
                && let Some(band) = rows.row(line)
            {
                if look.classic {
                    code_clip.rect_filled(band, 0.0, classic::hover_band());
                    let left = rows.text_origin(band).x;
                    if let Some(spans) = lines.get(line)
                        && let Some(text) = node.content.lines().nth(line)
                        && let Some((_, _, x0, x1)) = word_under(&code_clip, lod, spans, text, pointer.x - left, font_size * zoom, look)
                    {
                        let word = egui::Rect::from_min_max(egui::pos2(left + x0, band.top()), egui::pos2(left + x1, band.bottom()));
                        code_clip.rect_filled(word, 2.0, classic::hover_token());
                    }
                } else {
                    code_clip.rect_filled(band, 0.0, egui::Color32::from_white_alpha(10));
                }
            }

            match lod.render_mode() {
                RenderMode::Text if rows.projected.is_some() => {
                    paint_projected_code(&code_clip, lines, &rows, font_size * zoom, look);
                }
                RenderMode::Text => {
                    draw_line_numbers(
                        &code_clip,
                        lines.len(),
                        egui::pos2(screen_rect.left() + GUTTER_RIGHT * zoom, code_origin.y),
                        line_h,
                        font_size * zoom,
                        look,
                    );
                    draw_code_text(&code_clip, lines, code_origin, line_h, font_size * zoom, look)
                }
                RenderMode::Minimap if rows.projected.is_some() => {
                    paint_projected_bars(&code_clip, lines, &rows, font_size * zoom, look);
                }
                RenderMode::Minimap => {
                    draw_code_bars(&code_clip, lines, code_origin, line_h, font_size * zoom, zoom, look)
                }
                RenderMode::None => (),
            }

            // A long file ends with a clickable row; the cut-off lines'
            // edges and symbols attach to it.
            if node.marker_row().is_some() {
                paint_long_file_marker(&code_clip, node, screen_rect, code_origin.y + node.marker_offset() * line_h, line_h, font_size * zoom, theme);
            }
        }
        for (rect, name, alpha) in &classic_names {
            classic::file_label(painter, *rect, zoom, name, *alpha);
        }
        for (x, name, alpha) in &classic_pills {
            classic::sticky_pill(painter, *x, canvas_rect.top() + 6.0, name, *alpha);
        }
        if let Some((id, item, rect)) = classic_region
            && let Some(node) = self.state.node_store.get_file(id)
        {
            let name = self.state.cst.region_name(node, &item);
            classic::region_hover(painter, rect, name, canvas_rect);
        }
        self.pin_marks = pin_marks;
    }

    /// A file at Architecture and at Package: a card with a title band
    /// (icon, name, `file`) and, at Package, its ghosts under it.
    fn draw_semantic_file_card(&self, painter: &egui::Painter, node: &crate::nodes::file_node::FileNode, rect: egui::Rect, border: egui::Color32, zoom: f32) {
        painter.rect_filled(rect, 2.0, self.state.look().node_bg);
        let label_size = crate::ui::tokens::LevelGeometry::for_mode(self.state.canvas_mode()).file_title_px(zoom, MIN_LABEL_PX).min(14.0);
        let header = egui::Rect::from_min_size(rect.left_top(), egui::vec2(rect.width(), label_size * 1.4 + 6.0 * zoom));
        let titled = rect.height() >= header.height();
        if titled {
            let clip = painter.with_clip_rect(header.intersect(painter.clip_rect()));
            clip.rect_filled(header, 2.0, scope_palette(Hue::File).well);
            crate::canvas::card_style::paint_file_header(&clip, header, label_size, zoom, node.file_name());
        }
        painter.rect_stroke(rect, 2.0, egui::Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
        if self.state.canvas_mode() == CanvasMode::Package {
            let top = if titled { header.bottom() } else { rect.top() };
            self.draw_construct_ghosts(painter, node, egui::Rect::from_min_max(egui::pos2(rect.left(), top), rect.max).shrink(1.0), zoom);
        }
    }

    /// Package: the Module cards of the file as ghosts in `body`, the part of
    /// its card under the title: a rectangle in the hue of each card, two
    /// levels deep, and a thin strip for the lines in no card. No text.
    fn draw_construct_ghosts(&self, painter: &egui::Painter, node: &crate::nodes::file_node::FileNode, body: egui::Rect, zoom: f32) {
        let Some((cards, wells, size)) = self.semantic_blocks.module_shapes(node.id) else {
            return;
        };
        // The Module layout, scaled to fit the body as it is: its columns
        // and lanes keep their proportions.
        let rows = size.y;
        let aspect = size.x / (rows * line_height(self.state.settings.font_size)).max(1.0);
        let width = body.width().min(body.height() * aspect);
        let body = egui::Rect::from_min_size(body.min, egui::vec2(width, width / aspect.max(1e-3)));
        let stroke = (zoom * 6.0).clamp(0.5, 1.0);
        let file = scope_palette(Hue::File);
        for ghost in package_ghosts(&cards, wells, rows, body) {
            match ghost.hue.map(scope_palette) {
                Some(palette) if !ghost.strip => {
                    painter.rect(ghost.rect, 1.0, palette.bg, egui::Stroke::new(stroke, palette.border), egui::StrokeKind::Inside);
                }
                _ => {
                    painter.rect_filled(ghost.rect, 0.0, file.border);
                }
            }
        }
    }

    /// What the wires of a semantic level need of this frame: the nodes on the
    /// screen they must not cross, and the edges on a cycle. `None` at Classic.
    fn wire_context(&self) -> Option<edge_renderer::WireContext> {
        let mode = self.state.canvas_mode();
        if mode == CanvasMode::Classic {
            return None;
        }
        let store = &self.state.node_store;
        let viewport = &self.state.viewport;
        let canvas = self.state.canvas_rect;
        let obstacles = if mode == CanvasMode::Architecture {
            store
                .view
                .zoom_collapsed
                .iter()
                .filter_map(|id| store.get_folder(*id))
                .map(|folder| viewport.world_to_screen_rect(folder.bounds))
                .filter(|rect| rect.intersects(canvas))
                .collect()
        } else {
            let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
            store
                .file_nodes
                .values()
                .filter(|node| !store.view.hidden_files.contains(&node.id))
                .map(|node| viewport.world_to_screen_rect(node.world_rect(width, font)))
                .filter(|rect| rect.intersects(canvas))
                .collect()
        };
        // The open trace: its trail in gold, what it meets lit, the rest quiet.
        let traced = crate::trace::actions::on_canvas(&self.state);
        let ends = |pairs: Vec<(crate::trace::actions::CanvasMark, crate::trace::actions::CanvasMark)>| {
            let focus = |mark: crate::trace::actions::CanvasMark| edge_renderer::WireFocus { node: mark.node, lines: mark.lines };
            pairs.into_iter().map(|(from, to)| (focus(from), focus(to))).collect::<Vec<_>>()
        };
        Some(edge_renderer::WireContext {
            obstacles,
            cycles: self.state.relations.cycle_edges().clone(),
            wire_count: self.state.edge_store.len(),
            focus: self.wire_focus(),
            pointer: self.state.hover_screen,
            trace: ends(traced.as_ref().map(|trace| trace.trail.clone()).unwrap_or_default()),
            lit: ends(traced.as_ref().map(|trace| trace.lit()).unwrap_or_default()),
            tracing: traced.is_some(),
        })
    }

    /// Where a construct is drawn: its card at Module and Code, else its file.
    fn construct_rect(&self, key: &crate::model::ConstructKey) -> Option<egui::Rect> {
        let node_id = crate::trace::actions::node_of(&self.state, key)?;
        let node = self.state.node_store.get_file(node_id)?;
        let area = semantic_area(&self.state, node);
        let construct = self.state.constructs.read(node_id)?;
        let card = matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module)
            .then(|| construct.get(key))
            .flatten()
            .filter(|construct| construct.kind != crate::model::ConstructKind::File)
            .and_then(|construct| self.semantic_blocks.card_starting_at(node_id, construct.decl_line, &area));
        Some(card.unwrap_or(area.file))
    }

    /// The hull of the chosen group of the open walkthrough: an outline in
    /// the group's color around its constructs, with the group's title. It is
    /// drawn over the map and is not part of it.
    fn draw_overlay_hull(&self, painter: &egui::Painter) {
        let Some((index, title, keys)) = self.state.overlays.hull() else { return };
        let rects: Vec<egui::Rect> = keys.iter().filter_map(|key| self.construct_rect(key)).map(|rect| rect.expand(10.0)).collect();
        let outline = crate::overlays::hull(&rects);
        if outline.len() < 3 {
            return;
        }
        let hulls = crate::ui::tokens::tokens().hulls;
        let color = hulls[index % hulls.len()];
        // A glow of wider, fainter strokes under the solid line.
        for (width, alpha) in [(12.0_f32, 0.06), (7.0, 0.12)] {
            painter.add(egui::Shape::closed_line(outline.clone(), egui::Stroke::new(width, color.gamma_multiply(alpha))));
        }
        painter.add(egui::Shape::convex_polygon(outline.clone(), color.gamma_multiply(0.07), egui::Stroke::new(2.0_f32, color)));
        let top = outline.iter().copied().min_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))).unwrap_or(outline[0]);
        if !title.is_empty() {
            painter.text(top - egui::vec2(0.0, 6.0), egui::Align2::LEFT_BOTTOM, title, egui::FontId::proportional(12.5), color);
        }
    }

    /// The card under the pointer, or the file when the level draws no cards
    /// (or the pointer is on none): the wires that touch it are lit.
    fn wire_focus(&self) -> Option<edge_renderer::WireFocus> {
        let pointer = self.state.hover_screen?;
        let world = self.state.viewport.screen_to_world(pointer);
        let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
        let node = self.state.node_store.node_at_position(world, width, font)?;
        let file = self.state.node_store.get_file(node)?;
        let lines = matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module)
            .then(|| self.semantic_blocks.card_at(node, pointer, &semantic_area(&self.state, file)))
            .flatten()
            .map(|(symbol, _)| (symbol.span.start, symbol.span.end));
        Some(edge_renderer::WireFocus { node, lines })
    }

    /// For each file, the lines the selected cards and their wires are on: a
    /// card that holds none of them is not part of what is being read and is
    /// drawn veiled. `None` when no card is selected.
    fn related_lines(&self) -> Option<HashMap<u64, HashSet<usize>>> {
        let selection = &self.state.selection;
        if selection.symbols().is_empty() || !matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module) {
            return None;
        }
        let mut lines: HashMap<u64, HashSet<usize>> = HashMap::new();
        for symbol in selection.symbols() {
            lines.entry(symbol.node_id).or_default().insert(symbol.span.start);
        }
        for edge in self.state.edge_store.all_edges().filter(|edge| edge.is_selected(selection)) {
            for (node, span) in [(edge.source_node, edge.source_span), (edge.target_node, edge.target_span)] {
                if let Some(span) = span {
                    lines.entry(node).or_default().insert(span.start);
                }
            }
        }
        Some(lines)
    }

    fn draw_edges(
        &mut self,
        painter: &egui::Painter,
        candidates: &[edge_renderer::Candidate],
        layer: edge_renderer::EdgeLayer,
    ) -> Option<edge_renderer::WireHover> {
        profiling::function_scope!();
        let wires = self.wire_context();
        // LSP "Dim Dependency Edges": while a symbol is active.
        let symbol_active =
            !self.state.selection.symbols().is_empty() || !self.state.lsp.pins.is_empty();
        // The dim stays 500 ms after the last symbol goes (v2 "restores with a delay").
        let now = self.repaint.input(|i| i.time);
        if symbol_active {
            self.state.lsp.dim_until = now + crate::ui::lsp_panel::DIM_RESTORE_DELAY;
        }
        let holding = !symbol_active && now < self.state.lsp.dim_until;
        if holding {
            self.repaint.request_repaint_after(std::time::Duration::from_millis(100));
        }
        let lsp = &self.state.settings.lsp;
        let symbol_dim = (lsp.dim_edges && (symbol_active || holding)).then_some(lsp.dim_pct);
        let viewport = &self.state.viewport;
        let zoom = viewport.zoom;
        let lod = LodLevel::from_zoom(zoom);
        let font_size = self.state.settings.font_size;
        let node_width = self.state.settings.node_width;
        let look = self.state.look();
        let highlighter = &mut self.highlighter;
        let mut symbol_rect = |node: &crate::nodes::file_node::FileNode, name: crate::edges::edge_store::NameSpan| {
            if self.state.canvas_mode().is_overview() || !lod.draws_code()
                || (self.state.canvas_mode() == CanvasMode::Module && self.semantic_blocks.has_blocks(node.id))
                || name.line >= node.code_lines()
            {
                return None;
            }
            // A node off screen is neither highlighted nor measured: the edge
            // meets it at its port, out of sight anyway.
            let node_screen = viewport.world_to_screen_rect(node.world_rect(node_width, font_size));
            if !painter.clip_rect().intersects(node_screen) {
                return None;
            }
            let spans = highlighter.highlight_file(&node.path, &node.content).get(name.line)?;
            let (x0, x1) = name_x_range(painter, lod, spans, name.start_byte, name.end_byte, font_size * zoom, look)?;
            let rows = code_rows(&self.state, &self.semantic_blocks, node);
            let row = rows.row(name.line)?;
            let origin = rows.text_origin(row);
            let line_h = line_height(font_size) * zoom;
            let line_top = origin.y;
            let (top, height) = if lod.render_mode() == RenderMode::Text {
                let text = node.content.lines().nth(name.line)?.get(name.start_byte..name.end_byte)?;
                let height = painter.layout_no_wrap(text.to_string(), code_font(look, font_size * zoom), egui::Color32::PLACEHOLDER).size().y;
                (line_top, height)
            } else {
                let height = (line_h - 2.0).max(1.0);
                (line_top + (line_h - height) * 0.5, height)
            };
            let rect = egui::Rect::from_min_max(
                egui::pos2(origin.x + x0, top),
                egui::pos2(origin.x + x1, top + height),
            );
            if rows.projected.is_none() {
                return node_screen.contains_rect(rect).then_some(rect);
            }
            let clipped = rect.intersect(row);
            clipped.is_positive().then_some(clipped)
        };
        let mut projected_anchor = |node: &crate::nodes::file_node::FileNode, span: Option<crate::analysis::dependencies::LineSpan>| {
            let mode = self.state.canvas_mode();
            if mode.is_overview() {
                Some(semantic_area(&self.state, node).file)
            } else if mode == CanvasMode::Module {
                self.semantic_blocks.tile_for_line(node.id, span?.start, &semantic_area(&self.state, node))
            } else if mode == CanvasMode::Code {
                let rows = code_rows(&self.state, &self.semantic_blocks, node);
                if rows.projected.is_none() {
                    return None;
                }
                rows.row(node.anchor_row(span?.start)?)
            } else {
                None
            }
        };
        edge_renderer::draw_edges(
            painter,
            candidates,
            &self.state.edge_store,
            &self.state.node_store,
            &self.state.viewport,
            &self.state.edge_style,
            &self.state.selection,
            self.state.settings.font_size,
            &mut symbol_rect,
            &mut projected_anchor,
            &edge_renderer::CollapseRouting {
                merge: self.state.settings.folders.merge_collapsed_edges
                    || self.state.canvas_mode() == CanvasMode::Architecture,
                over_cards: matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code),
                symbol_dim,
                wires,
            },
            layer,
        )
    }

    /// Out of View: a tag with the file name at the canvas border for every
    /// file holding a pinned entry that is off screen; clicking pans there.
    fn draw_out_of_view_tags(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, canvas_rect: egui::Rect) {
        if !self.state.settings.lsp.out_of_view {
            return;
        }
        let tags = ui::pin_overlay::out_of_view(&self.state, canvas_rect);
        for tag in tags {
            let galley = painter.layout_no_wrap(tag.name.clone(), egui::FontId::proportional(11.0), egui::Color32::WHITE);
            let rect = egui::Rect::from_center_size(tag.at, galley.size() + egui::vec2(14.0, 6.0));
            let rect = rect.translate(egui::vec2(
                (canvas_rect.left() + 4.0 - rect.left()).max(0.0) - (rect.right() - canvas_rect.right() + 4.0).max(0.0),
                0.0,
            ));
            let response = ui.interact(rect, egui::Id::new(("out_of_view", tag.node_id)), egui::Sense::click());
            let fill = if response.hovered() { self.state.theme.control_active } else { self.state.theme.control_bg };
            painter.rect_filled(rect, 6.0, fill);
            painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, self.state.theme.selection), egui::StrokeKind::Inside);
            painter.galley(rect.min + egui::vec2(7.0, 3.0), galley, egui::Color32::WHITE);
            if response.clicked() {
                let vp = &mut self.state.viewport;
                let target = canvas_rect.center().to_vec2() / vp.zoom - tag.world_center.to_vec2();
                if self.state.settings.lsp.smooth_transition {
                    vp.pan_target = Some(target);
                } else {
                    vp.offset = target;
                }
            }
        }
    }

    fn collect_node_rects(&self) -> Vec<egui::Rect> {
        input::frame_node_rects(&self.state)
    }

    /// The folder frames the minimap outlines: the ones the canvas shows as
    /// frames, outer first. None while Hide Folders is on.
    fn minimap_folder_frames(&self) -> Vec<egui::Rect> {
        let store = &self.state.node_store;
        if self.state.settings.folders.hide_folders || self.state.look().minimap.frame.is_none() {
            return Vec::new();
        }
        let root = self.state.loaded_dir.clone().unwrap_or_default();
        let mut frames: Vec<(usize, egui::Rect)> = store
            .folder_nodes
            .iter()
            .filter(|(id, folder)| {
                !store.view.hidden_folders.contains(id) && folder.bounds.is_positive() && !store.layout_collapsed(**id)
            })
            .map(|(&id, folder)| (store.folder_depth(id, &root), folder.bounds))
            .collect();
        frames.sort_by_key(|&(depth, _)| depth);
        frames.into_iter().map(|(_, rect)| rect).collect()
    }

    /// The canvas the minimap sits in the bottom-right corner of: cut above
    /// the trace tray when the tray reaches under the card.
    fn minimap_room(&self, canvas_rect: egui::Rect) -> egui::Rect {
        let width = self.minimap.card_rect(&self.state.look().minimap, canvas_rect).width() + 12.0;
        self.state.above_tray(canvas_rect, canvas_rect.right() - width, canvas_rect.right())
    }

    /// The minimap of this frame: its card and where the world is on it.
    pub fn minimap_geometry(&self) -> Option<(egui::Rect, crate::canvas::minimap::MapTransform)> {
        if !self.state.settings.show_minimap {
            return None;
        }
        let style = &self.state.look().minimap;
        let canvas = self.minimap_room(self.state.canvas_rect);
        let map = self.minimap.transform(style, &self.collect_node_rects(), &self.minimap_folder_frames(), canvas)?;
        Some((self.minimap.card_rect(style, canvas), map))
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
        if (self.state.canvas_mode() != CanvasMode::Classic || self.state.trace.is_some())
            && crate::workspace::refresh_relations_in_background(&mut self.state, Some(ctx.clone()))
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

/// Width of the text inside a welcome card.
const CARD_WIDTH: f32 = 270.0;

impl SpatialCodingApp {
    fn draw_welcome_screen(&mut self, ctx: &egui::Context) {
        let theme = self.state.theme.clone();
        let recents = self.state.settings.recent_folders.clone();
        let example = example_workspace();
        let mut actions: Vec<crate::commands::AppAction> = Vec::new();
        let mut command: Option<&'static str> = None;
        egui::Area::new(egui::Id::new("welcome"))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // Two cards side by side, as wide as 270 px, or one over the
                // other when the window cannot hold both.
                let screen = ctx.screen_rect().width();
                let margin = 16.0;
                let side_by_side = screen >= 2.0 * (CARD_WIDTH + 2.0 * margin) + 40.0;
                let inner_width = if side_by_side {
                    CARD_WIDTH
                } else {
                    (screen - 2.0 * margin - 40.0).clamp(120.0, CARD_WIDTH)
                };
                let card = |ui: &mut egui::Ui, title: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                    egui::Frame::NONE
                        .fill(theme.panel_bg)
                        .stroke(egui::Stroke::new(1.0_f32, theme.panel_border))
                        .corner_radius(10.0)
                        .inner_margin(margin)
                        .show(ui, |ui| {
                            // A card inherits its row's horizontal layout, in
                            // which labels never wrap: lay its body out top-down.
                            ui.allocate_ui_with_layout(
                                egui::vec2(inner_width, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(inner_width);
                                    ui.set_min_height(150.0);
                                    ui.label(egui::RichText::new(title).strong().size(15.0));
                                    ui.add_space(6.0);
                                    add(ui);
                                },
                            );
                        });
                };
                ui.vertical_centered(|ui| {
                    ui.heading("SpatialCoding");
                    ui.label(egui::RichText::new("Spatial code visualization").color(theme.text_muted));
                    ui.add_space(12.0);
                });
                let cards = |ui: &mut egui::Ui| {
                    card(ui, "Local Server", &mut |ui| {
                        ui.label("Language servers run on this machine, one per workspace, started as child processes: rust-analyzer, typescript-language-server, pyright and gopls.");
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new("Folders, diffs and file watching work without a server.").small().color(theme.text_muted));
                    });
                    card(ui, "Repository", &mut |ui| {
                        if ui.button("Open folder...").clicked() {
                            actions.push(crate::commands::AppAction::PickFolder);
                        }
                        if !recents.is_empty() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Recent").small().color(theme.text_muted));
                            for dir in recents.iter().take(4) {
                                let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string());
                                if ui.link(name).on_hover_text(dir.display().to_string()).clicked() {
                                    actions.push(crate::commands::AppAction::OpenFolder(dir.clone()));
                                }
                            }
                        }
                        if let Some(dir) = &example {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new("Example").small().color(theme.text_muted));
                            if ui.link("showcase workspace").on_hover_text(dir.display().to_string()).clicked() {
                                actions.push(crate::commands::AppAction::OpenFolder(dir.clone()));
                            }
                        }
                    });
                };
                if side_by_side {
                    ui.horizontal_top(cards);
                } else {
                    ui.vertical_centered(cards);
                }
                ui.add_space(10.0);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Docs").clicked() {
                            command = Some("ui:toggleDocsWindow");
                        }
                        if ui.button("Shortcuts").clicked() {
                            command = Some("ui:openShortcutsPanel");
                        }
                        if ui.button("Command Palette").clicked() {
                            command = Some("ui:toggleCommandPalette");
                        }
                    });
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Ctrl+/ for shortcuts").small().color(theme.text_muted));
                });
            });
        self.state.pending_app_actions.extend(actions);
        if let Some(id) = command
            && let Err(e) = crate::commands::run(&mut self.state, id, &serde_json::Value::Null)
        {
            tracing::warn!(command = ?id, error = %e, "command failed");
        }
        self.run_app_actions();
    }
}

/// The checked-in showcase workspace, when the app runs from the repository
/// (or a directory below it).
fn example_workspace() -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    cwd.ancestors()
        .map(|dir| dir.join("examples").join("showcase"))
        .find(|dir| dir.is_dir())
}

use crate::canvas::look::{CanvasLook, css_rgba};
use crate::highlight::palette::HighlightedLine;

/// Approximate advance of one monospace glyph, as a fraction of font size.
const MONO_ADVANCE: f32 = 0.6;

/// Outline of the CST node at a selected edge's end (CST panel).
const CST_EDGE_NODE_COLOR: egui::Color32 = egui::Color32::from_rgb(0x8b, 0xd5, 0xa6);

/// A folder that only holds one folder and no file of its own: with Merge
/// Empty Folders it draws nothing and its child's label says both names.
fn is_pass_through(store: &crate::nodes::node_store::NodeStore, id: u64) -> bool {
    let Some(folder) = store.get_folder(id) else { return false };
    if folder.file_count > 0 {
        return false;
    }
    store.nested_folders(id) == 1
}

/// The title of a directory waiting to be painted over the frames.
struct DirectoryTitle {
    band: egui::Rect,
    /// How far the text goes: what a later title must not cover.
    reach: egui::Rect,
    text: String,
    fade: f32,
}

/// A directory's names as a level writes them: `crates/ › ignore/`.
fn directory_path(parts: &[String]) -> String {
    parts.iter().map(|part| format!("{part}/")).collect::<Vec<_>>().join(card_style::DIRECTORY_JOIN)
}

/// A directory at a semantic level: its content on the well of the
/// directory recipe, inside a square outline. `accent` colors the outline of
/// a directory with changes and `selected` that of a selected one.
fn paint_directory_box(painter: &egui::Painter, rect: egui::Rect, zoom: f32, accent: Option<egui::Color32>, selected: Option<egui::Color32>, fade: f32) {
    let dir = scope_palette(Hue::Directory);
    let width = (2.0 * zoom).clamp(1.0, 2.0);
    painter.rect_filled(rect, 0.0, dir.well.gamma_multiply(fade));
    let stroke = match selected {
        Some(color) => egui::Stroke::new(width + 1.0, color),
        None => egui::Stroke::new(width, accent.unwrap_or(dir.border).gamma_multiply(fade)),
    };
    painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Outside);
}

/// A folder's label and the pass-through folders above it, outermost first.
fn merged_parts(store: &crate::nodes::node_store::NodeStore, id: u64) -> Vec<String> {
    let mut parts = vec![store.get_folder(id).map(|f| f.label.clone()).unwrap_or_default()];
    let mut parent = store.folder_parent(id);
    while let Some(p) = parent {
        if !is_pass_through(store, p) {
            break;
        }
        if let Some(f) = store.get_folder(p) {
            parts.push(f.label.clone());
        }
        parent = store.folder_parent(p);
    }
    parts.reverse();
    parts
}

/// Smallest font size, in screen pixels, at which a file name is drawn;
/// a name that only fits its node smaller than this is skipped.
pub(crate) const FILE_NAME_MIN_PX: f32 = 5.0;

/// Like `f32::clamp`, but returns the middle of the range instead of
/// panicking when `lo > hi` (a node or canvas too narrow for its margins).
pub(crate) fn clamp_or_mid(v: f32, lo: f32, hi: f32) -> f32 {
    if lo <= hi {
        v.clamp(lo, hi)
    } else {
        (lo + hi) * 0.5
    }
}

/// The files under each of the folders in `cards`, by walking up from each
/// file: a file counts for every card above it.
fn files_under_cards<'a>(
    store: &'a crate::nodes::node_store::NodeStore,
    cards: &std::collections::HashSet<u64>,
) -> std::collections::HashMap<u64, Vec<&'a crate::nodes::file_node::FileNode>> {
    let mut map: std::collections::HashMap<u64, Vec<&crate::nodes::file_node::FileNode>> = Default::default();
    if cards.is_empty() {
        return map;
    }
    for file in store.file_nodes.values() {
        let mut folder = store.file_folder(file.id);
        while let Some(id) = folder {
            if cards.contains(&id) {
                map.entry(id).or_default().push(file);
            }
            folder = store.folder_parent(id);
        }
    }
    map
}

/// Draws `text` with a font no larger than `max_px`, shrunk to fit `max_width`.
/// Skips drawing when it would be too small to read.
#[allow(clippy::too_many_arguments)]
fn draw_fitted_label(
    painter: &egui::Painter,
    text: &str,
    pos: egui::Pos2,
    align: egui::Align2,
    max_width: f32,
    max_px: f32,
    min_px: f32,
    color: egui::Color32,
) {
    let chars = text.chars().count().max(1) as f32;
    let px = max_px.min((max_width - 4.0) / (chars * MONO_ADVANCE));
    if px < min_px.max(1.0) {
        return;
    }
    // Proportional, as v2's file labels; the mono advance over-estimates
    // its width, so the fit stays conservative.
    painter.text(pos, align, text, egui::FontId::proportional(px), color);
}

/// Full LOD: the line numbers, right-aligned at `right_top.x`.
fn draw_line_numbers(
    painter: &egui::Painter,
    count: usize,
    right_top: egui::Pos2,
    line_h: f32,
    font_px: f32,
    look: &CanvasLook,
) {
    let font = line_number_font(look, font_px);
    let color = look.line_number;
    let rows = visible_code_rows(right_top.y, line_h, count, painter.clip_rect());
    for i in rows {
        painter.text(
            egui::pos2(right_top.x, right_top.y + i as f32 * line_h),
            egui::Align2::RIGHT_TOP,
            (i + 1).to_string(),
            font.clone(),
            color,
        );
    }
}

/// Full LOD: real syntax-highlighted text.
fn draw_code_text(
    painter: &egui::Painter,
    lines: &[HighlightedLine],
    origin: egui::Pos2,
    line_h: f32,
    font_px: f32,
    look: &CanvasLook,
) {
    let font = code_font(look, font_px);
    let rows = visible_code_rows(origin.y, line_h, lines.len(), painter.clip_rect());
    for (i, spans) in lines.iter().enumerate().take(rows.end).skip(rows.start) {
        let y = origin.y + i as f32 * line_h;
        let mut x = origin.x;
        for (style, text) in spans {
            let text = text.trim_end_matches(['\n', '\r']);
            if text.is_empty() {
                continue;
            }
            let rect = painter.text(
                egui::pos2(x, y),
                egui::Align2::LEFT_TOP,
                text,
                font.clone(),
                look.syntax.color(*style),
            );
            x += rect.width();
        }
    }
}

fn semantic_area(state: &AppState, node: &crate::nodes::file_node::FileNode) -> CardArea {
    let zoom = state.viewport.zoom;
    let file = state.viewport.world_to_screen_rect(node.world_rect(state.settings.node_width, state.settings.font_size));
    CardArea {
        file, first_line_y: file.top() + (HEADER_HEIGHT + CODE_PADDING) * zoom,
        line_h: line_height(state.settings.font_size) * zoom,
        body_rows: node.marker_offset(), zoom, mode: state.canvas_mode(),
    }
}

fn code_rows<'a>(state: &AppState, cache: &'a SemanticCache, node: &crate::nodes::file_node::FileNode) -> CodeRows<'a> {
    CodeRows {
        area: semantic_area(state, node),
        projected: cache.code_rows(node.id, state.canvas_mode()),
        visible_lines: node.visible_lines(),
        tail_row: node.marker_offset(),
    }
}

/// The code of a file drawn as cards: each line in the row its card gives
/// it, with no line numbers. A blank line between cards has a row of no
/// height and is not drawn.
fn paint_projected_code(painter: &egui::Painter, lines: &[HighlightedLine], rows: &CodeRows<'_>, font_px: f32, look: &CanvasLook) {
    for (line, spans) in lines.iter().enumerate() {
        let Some(row) = rows.row(line).filter(|row| row.height() >= 1.0 && painter.clip_rect().intersects(*row)) else { continue };
        let mut origin = rows.text_origin(row);
        let code = painter.with_clip_rect(egui::Rect::from_min_max(origin, row.max).intersect(painter.clip_rect()));
        for (style, token) in spans {
            let token = token.trim_end_matches(['\n', '\r']);
            if !token.is_empty() {
                let rect = code.text(origin, egui::Align2::LEFT_TOP, token, code_font(look, font_px), look.syntax.color(*style));
                origin.x += rect.width();
            }
        }
    }
}

/// The token bars of a file drawn as cards, zoomed out: the bars of each
/// line in the row its card gives it.
fn paint_projected_bars(painter: &egui::Painter, lines: &[HighlightedLine], rows: &CodeRows<'_>, font_px: f32, look: &CanvasLook) {
    let char_w = code_char_width(font_px);
    for (line, spans) in lines.iter().enumerate() {
        let Some(row) = rows.row(line).filter(|row| row.height() >= 1.0 && painter.clip_rect().intersects(*row)) else { continue };
        let origin = rows.text_origin(row);
        let bar_h = (row.height() - 2.0).max(1.0);
        let clipped = painter.with_clip_rect(row.intersect(painter.clip_rect()));
        line_bars(&clipped, spans, origin.x, origin.y + (row.height() - bar_h) * 0.5, char_w, bar_h, row.height() >= 4.0, look);
    }
}

fn paint_long_file_marker(
    painter: &egui::Painter,
    node: &crate::nodes::file_node::FileNode,
    file: egui::Rect,
    y: f32,
    line_h: f32,
    font_px: f32,
    theme: &ui::theme::Theme,
) {
    let rect = egui::Rect::from_min_size(egui::pos2(file.left(), y), egui::vec2(file.width(), line_h));
    painter.rect_filled(rect, 0.0, theme.accent.gamma_multiply(0.14));
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        egui::Stroke::new(1.0_f32, theme.accent.gamma_multiply(0.6)),
    );
    let hidden = node.line_count - node.code_lines();
    draw_fitted_label(
        painter, &format!("Long file · {hidden} more lines · click to expand"),
        rect.center(), egui::Align2::CENTER_CENTER, rect.width(),
        font_px.clamp(6.0, 13.0), 5.0, theme.text_primary,
    );
}

/// Paints the CST of one file as tinted rectangles: fill at the level's base
/// alpha times the type's fill alpha, and the type's border. Nodes the level
/// culls (`depth >= {2,2,2,3,3}` and fewer than `{1,1,1,100,100}` lines) and
/// hidden types are skipped. The alphas are the reference's, composited as
/// its page does (`css_rgba`): a region at 4% is a faint wash over the node,
/// and nested regions add up. With Semantic Nodes Only on, only the nodes the
/// Symbol Mapping lists are painted: a tinted region is a whole declaration
/// or statement, not every identifier and literal inside it stacked over it.
#[allow(clippy::too_many_arguments)]
fn paint_cst_tint(
    painter: &egui::Painter,
    items: &[crate::ui::cst_panel::TintItem],
    settings: &crate::state::CstSettings,
    lod: LodLevel,
    origin: egui::Pos2,
    line_h: f32,
    char_w: f32,
    pointer: Option<egui::Pos2>,
) -> Option<(usize, egui::Rect)> {
    let clip = painter.clip_rect();
    let mut styles: HashMap<&str, crate::analysis::cst_style::CstTypeStyle> = HashMap::new();
    // The painted region under the pointer: the last one is the innermost,
    // because a node comes after the nodes that hold it.
    let mut hovered = None;
    for (index, item) in items.iter().enumerate() {
        if settings.semantic_only && !item.semantic {
            continue;
        }
        let lines = item.end_line + 1 - item.start_line;
        if lod.culls_cst(item.depth, lines) {
            continue;
        }
        let rect = egui::Rect::from_min_max(
            origin + egui::vec2(item.x0 as f32 * char_w, item.start_line as f32 * line_h),
            origin + egui::vec2(item.x1 as f32 * char_w, (item.end_line + 1) as f32 * line_h),
        );
        if !rect.intersects(clip) || rect.width() < 0.5 || rect.height() < 0.5 {
            continue;
        }
        let style = styles.entry(item.kind.as_str()).or_insert_with(|| settings.style_for(&item.kind));
        if !style.visible {
            continue;
        }
        if pointer.is_some_and(|at| rect.contains(at) && clip.contains(at)) {
            hovered = Some((index, rect));
        }
        let [r, g, b] = style.color;
        let alpha = (lod.cst_base_alpha() * style.fill_alpha).clamp(0.0, 1.0);
        let to_u8 = |a: f32| (a * 255.0).round() as u8;
        match style.fill {
            crate::analysis::cst_style::FillMode::Solid => {
                painter.rect_filled(rect, 0.0, css_rgba(r, g, b, to_u8(alpha)));
            }
            crate::analysis::cst_style::FillMode::Gradient => {
                let [r2, g2, b2] = style.color_end;
                let left = css_rgba(r, g, b, to_u8(alpha));
                let right = css_rgba(r2, g2, b2, to_u8(alpha));
                let mut mesh = egui::Mesh::default();
                let i = mesh.vertices.len() as u32;
                for (pos, color) in [
                    (rect.left_top(), left),
                    (rect.right_top(), right),
                    (rect.right_bottom(), right),
                    (rect.left_bottom(), left),
                ] {
                    mesh.vertices.push(egui::epaint::Vertex { pos, uv: egui::epaint::WHITE_UV, color });
                }
                mesh.indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
                painter.add(egui::Shape::mesh(mesh));
            }
        }
        let stroke_alpha = to_u8(style.stroke_alpha(alpha));
        if stroke_alpha > 0 && style.border_width > 0.0 {
            let [br, bg, bb] = style.border_color;
            let stroke = egui::Stroke::new(
                style.border_width.max(0.5),
                css_rgba(br, bg, bb, stroke_alpha),
            );
            let s = style.sides;
            if s.top { painter.line_segment([rect.left_top(), rect.right_top()], stroke); }
            if s.right { painter.line_segment([rect.right_top(), rect.right_bottom()], stroke); }
            if s.bottom { painter.line_segment([rect.left_bottom(), rect.right_bottom()], stroke); }
            if s.left { painter.line_segment([rect.left_top(), rect.left_bottom()], stroke); }
        }
    }
    hovered
}

/// The word of a line under `x` (from the start of the line's text): its
/// bytes and where it is painted. A word is a run of letters, digits, `_`
/// and `$`. The place is measured on the painted spans, not worked out from
/// a column width, so it is the word the pointer is on at any zoom.
fn word_under(
    painter: &egui::Painter,
    lod: LodLevel,
    spans: &HighlightedLine,
    text: &str,
    x: f32,
    font_px: f32,
    look: &CanvasLook,
) -> Option<(usize, usize, f32, f32)> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut start = None;
    for (at, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
        match (start, is_word(c)) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                start = None;
                let Some((x0, x1)) = name_x_range(painter, lod, spans, from, at, font_px, look) else { continue };
                // Words are in order: one that starts past `x` ends the search.
                if x < x0 {
                    return None;
                }
                if x < x1 {
                    return Some((from, at, x0, x1));
                }
            }
            _ => (),
        }
    }
    None
}

/// Alpha of the minimap rectangles (`globalAlpha .4` in the reference).
const MINIMAP_ALPHA: f32 = 0.4;
/// L5 fill of a selected node (`#AED6FF`, the selected edge color).
fn semantic_selected() -> egui::Color32 {
    let [r, g, b] = crate::edges::style::SELECTED_COLOR.map(|c| (c * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, 90)
}
/// L5 fill of a node with working-tree changes (added green `#4CD964`).
fn semantic_diff() -> egui::Color32 {
    let [r, g, b] = crate::edges::style::ADDED_COLOR.map(|c| (c * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, 80)
}

/// L5 fill of a node with a result of the Search panel (the amber of a
/// reference, `#FBBF24`).
fn semantic_found() -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(0xFB, 0xBF, 0x24, 80)
}

/// Minified LOD: each token drawn as a colored bar (minimap style). When lines
/// get very thin, collapses to one bar per line to keep the shape count low.
fn draw_code_bars(
    painter: &egui::Painter,
    lines: &[HighlightedLine],
    origin: egui::Pos2,
    line_h: f32,
    font_px: f32,
    zoom: f32,
    look: &CanvasLook,
) {
    let char_w = code_char_width(font_px);
    // A bar is the line less two world pixels, so the gap between bars
    // shrinks with the zoom and the code stays a dense block far away.
    let bar_h = (line_h - 2.0 * zoom).max(1.0);
    let per_token = line_h >= 4.0;
    let rows = visible_code_rows(origin.y, line_h, lines.len(), painter.clip_rect());
    for (i, spans) in lines.iter().enumerate().take(rows.end).skip(rows.start) {
        let y = origin.y + i as f32 * line_h + (line_h - bar_h) * 0.5;
        line_bars(painter, spans, origin.x, y, char_w, bar_h, per_token, look);
    }
}

/// The bars of one line at `(x, y)`: one per token, or one for the whole
/// line when the line is too thin to tell tokens apart.
#[allow(clippy::too_many_arguments)]
fn line_bars(painter: &egui::Painter, spans: &HighlightedLine, x: f32, y: f32, char_w: f32, bar_h: f32, per_token: bool, look: &CanvasLook) {
    {
        let mut col = 0usize;
        let mut line_span: Option<(usize, usize, egui::Color32)> = None;
        for (style, text) in spans {
            let text = text.trim_end_matches(['\n', '\r']);
            let len = visual_width(text);
            let lead = visual_width(&text[..text.len() - text.trim_start().len()]);
            let trail = visual_width(&text[text.trim_end().len()..]);
            let (start, end) = (col + lead, col + len - trail);
            col += len;
            if end <= start {
                continue;
            }
            let color = look.syntax.color(*style).gamma_multiply(MINIMAP_ALPHA);
            if per_token {
                bar(painter, x, y, start, end, char_w, bar_h, color);
            } else {
                line_span = Some(match line_span {
                    Some((s, _, c)) => (s, end, c),
                    None => (start, end, color),
                });
            }
        }
        if let Some((s, e, c)) = line_span {
            bar(painter, x, y, s, e, char_w, bar_h, c);
        }
    }
}

/// Files retain all their rows; only painting is restricted to the viewport.
fn visible_code_rows(top: f32, line_h: f32, count: usize, clip: egui::Rect) -> std::ops::Range<usize> {
    if line_h <= 0.0 { return 0..0 }
    let start = (((clip.top() - top) / line_h).floor().max(0.0) as usize).min(count);
    let end = (((clip.bottom() - top) / line_h).ceil().max(0.0) as usize).min(count);
    start..end.max(start)
}

#[allow(clippy::too_many_arguments)]
fn bar(
    painter: &egui::Painter,
    x0: f32,
    y: f32,
    start: usize,
    end: usize,
    char_w: f32,
    h: f32,
    color: egui::Color32,
) {
    let rect = egui::Rect::from_min_size(
        egui::pos2(x0 + start as f32 * char_w, y),
        egui::vec2((end - start) as f32 * char_w, h),
    );
    painter.rect_filled(rect, 0.0, color);
}

/// Column width of `s`, counting tabs as 4.
fn visual_width(s: &str) -> usize {
    s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// Font of the code text inside a file node, for a node font size of
/// `font_px`. Everything that measures a glyph of the code asks for it here,
/// so a mark lines up with the text in either canvas mode.
fn code_font(look: &CanvasLook, font_px: f32) -> egui::FontId {
    egui::FontId::new(font_px, look.code_family.clone())
}

/// Font of the line numbers beside that code.
fn line_number_font(look: &CanvasLook, font_px: f32) -> egui::FontId {
    egui::FontId::new(font_px * 0.9, look.code_family.clone())
}

/// Approximate column width of the code font, as the minified bars use it.
fn code_char_width(font_px: f32) -> f32 {
    font_px * MONO_ADVANCE
}

/// Horizontal range, relative to the code origin, of bytes `start..end` of a
/// highlighted line as the current LOD draws it: measured span by span with
/// the real code font at full LOD (the same layout as [`draw_code_text`]),
/// in bar columns when minified. `None` when the range is not in the line.
fn name_x_range(
    painter: &egui::Painter,
    lod: LodLevel,
    spans: &HighlightedLine,
    start: usize,
    end: usize,
    font_px: f32,
    look: &CanvasLook,
) -> Option<(f32, f32)> {
    let char_w = code_char_width(font_px);
    let width = |s: &str| -> f32 {
        let s = s.trim_end_matches(['\n', '\r']);
        if s.is_empty() {
            return 0.0;
        }
        match lod.render_mode() {
            RenderMode::Text => painter
                .layout_no_wrap(s.to_string(), code_font(look, font_px), egui::Color32::PLACEHOLDER)
                .size()
                .x,
            _ => visual_width(s) as f32 * char_w,
        }
    };
    let x0 = x_at_byte(spans, start, &width)?;
    let x1 = x_at_byte(spans, end, &width)?;
    (x1 > x0).then_some((x0, x1))
}

/// x offset of byte `at` of the line made of `spans`: the width of every
/// span before it plus the part of the span it falls in. `None` when `at`
/// is past the line or not on a char boundary.
fn x_at_byte(spans: &HighlightedLine, at: usize, width: &dyn Fn(&str) -> f32) -> Option<f32> {
    let mut x = 0.0;
    let mut offset = 0;
    for (_, text) in spans {
        if at <= offset + text.len() {
            return Some(x + width(text.get(..at - offset)?));
        }
        x += width(text);
        offset += text.len();
    }
    None
}

/// Fill of a port and its row band: the import or symbol color, brighter
/// when the port carries the selection.
/// The endpoint rectangle of a connected line: alpha .05 at the border the
/// edge leaves from or enters through, fading to 0 across 75% of the node,
/// with a .25 stroke on that border (right for an import, left for an export).
fn paint_endpoint_rect(painter: &egui::Painter, row: egui::Rect, side: PortSide, emphasized: bool) {
    let boost = if emphasized { 2.0 } else { 1.0 };
    let base = crate::edges::style::MARKER_COLOR;
    let with = |a: f32| base.gamma_multiply((a * boost).min(1.0));
    let span = row.width() * crate::edges::geometry::ENDPOINT_RECT_SPAN;
    let (near_x, far_x) = match side {
        PortSide::Right => (row.right(), row.right() - span),
        PortSide::Left => (row.left(), row.left() + span),
    };
    let (near, far) = (with(0.05), with(0.0));
    let mut mesh = egui::Mesh::default();
    for (x, color) in [(near_x, near), (far_x, far)] {
        for y in [row.top(), row.bottom()] {
            mesh.vertices.push(egui::epaint::Vertex { pos: egui::pos2(x, y), uv: egui::epaint::WHITE_UV, color });
        }
    }
    mesh.indices.extend([0, 1, 3, 0, 3, 2]);
    painter.add(egui::Shape::mesh(mesh));
    painter.line_segment(
        [egui::pos2(near_x, row.top()), egui::pos2(near_x, row.bottom())],
        egui::Stroke::new(1.0_f32, with(0.25)),
    );
}

fn port_color(style: &crate::edges::style::EdgeStyleConfig, port: &Port) -> egui::Color32 {
    let rgb = match port.kind {
        PortKind::Import => style.import_port_color,
        PortKind::Symbol => style.symbol_port_color,
    };
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8;
    let color = egui::Color32::from_rgb(byte(rgb[0]), byte(rgb[1]), byte(rgb[2]));
    if port.emphasized {
        color.lerp_to_gamma(egui::Color32::WHITE, 0.35)
    } else {
        color
    }
}

/// Opens the trace tray on the construct declared on `line` of node `node`:
/// the block the hover bar is on, selected or not.
fn open_trace_on_symbol(state: &mut AppState, node: u64, line: usize, direction: crate::trace::Direction) {
    if let Some(key) = crate::trace::actions::construct_at(state, node, line) {
        crate::trace::actions::open(state, key, direction);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_or_mid_never_panics_on_inverted_bounds() {
        assert_eq!(clamp_or_mid(5.0, 0.0, 10.0), 5.0);
        assert_eq!(clamp_or_mid(-3.0, 0.0, 10.0), 0.0);
        assert_eq!(clamp_or_mid(99.0, 0.0, 10.0), 10.0);
        // Bounds from the reported panic: a ~15 px wide node, zoomed out.
        let x = clamp_or_mid(1396.0, 1418.4248, 1374.0844);
        assert!((x - 1396.2546).abs() < 0.01, "got {x}");
    }

    #[test]
    fn only_viewport_rows_are_painted_without_truncating_the_file() {
        let clip = egui::Rect::from_min_max(egui::pos2(0.0, 1000.0), egui::pos2(700.0, 1100.0));
        assert_eq!(visible_code_rows(0.0, 10.0, 10000, clip), 100..110);
        assert_eq!(visible_code_rows(0.0, 10.0, 105, clip), 100..105);
    }

    #[test]
    fn visual_width_counts_tabs_as_four_columns() {
        assert_eq!(visual_width(""), 0);
        assert_eq!(visual_width("abc"), 3);
        assert_eq!(visual_width("\tx"), 5);
        assert_eq!(visual_width("\t\t"), 8);
        assert_eq!(visual_width("olá"), 3, "counts chars, not bytes");
    }

    #[test]
    fn x_at_byte_sums_spans_before_the_byte_and_part_of_its_span() {
        let style = crate::highlight::palette::Paint::Class(crate::highlight::palette::TokenClass::Text);
        let line: HighlightedLine = vec![
            (style, "pub ".into()),
            (style, "struct".into()),
            (style, " Café {\n".into()),
        ];
        let cols = |s: &str| visual_width(s.trim_end_matches(['\n', '\r'])) as f32;
        assert_eq!(x_at_byte(&line, 0, &cols), Some(0.0));
        assert_eq!(x_at_byte(&line, 4, &cols), Some(4.0), "span boundary");
        assert_eq!(x_at_byte(&line, 6, &cols), Some(6.0), "inside a span");
        assert_eq!(x_at_byte(&line, 11, &cols), Some(11.0));
        assert_eq!(x_at_byte(&line, 16, &cols), Some(15.0), "é is one column, two bytes");
        assert_eq!(x_at_byte(&line, 15, &cols), None, "not a char boundary");
        assert_eq!(x_at_byte(&line, 99, &cols), None, "past the line");
    }

    #[test]
    fn name_mark_lines_up_with_the_drawn_glyphs() {
        let style = crate::highlight::palette::Paint::Class(crate::highlight::palette::TokenClass::Text);
        let text = "    pub struct SpatialCodingApp {\n";
        let line: HighlightedLine = ["    ", "pub", " ", "struct", " ", "SpatialCodingApp", " {\n"]
            .into_iter()
            .map(|s| (style, s.to_string()))
            .collect();
        let (start, end) = (15, 31);
        let font_px = 23.0;
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let painter = egui::Painter::new(ctx.clone(), egui::LayerId::background(), egui::Rect::EVERYTHING);
            // The look of the levels: a bare context has no font of the Classic family.
            let look = CanvasLook::for_mode(CanvasMode::Code);
            let (x0, x1) = name_x_range(&painter, LodLevel::L1, &line, start, end, font_px, look).unwrap();
            let galley = painter.layout_no_wrap(text.trim_end().to_string(), code_font(look, font_px), egui::Color32::WHITE);
            // Whole-line glyphs snap to pixels while the drawn spans are
            // summed, so allow 1 px; the old 0.6-advance guess was ~40 px off.
            let glyph_x = |i| galley.pos_from_ccursor(egui::text::CCursor::new(i)).min.x;
            assert!((x0 - glyph_x(start)).abs() <= 1.0, "start {x0} vs glyph {}", glyph_x(start));
            assert!((x1 - glyph_x(end)).abs() <= 1.0, "end {x1} vs glyph {}", glyph_x(end));
        });
    }
}
