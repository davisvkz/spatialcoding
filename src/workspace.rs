//! Canvas actions shared by the UI, keyboard shortcuts and startup options.
//!
//! Everything here works on [`AppState`] only, so it can be tested without a UI.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::fs::loader::{load_directory_filtered, read_file_content};
use crate::fs::tree::TreeNode;
use crate::canvas::semantic::CanvasMode;
use crate::state::AppState;
use crate::ui::lsp_panel::LineHighlight;

/// Newly opened files are placed on a grid until a layout is applied.
const GRID_COLUMNS: usize = 3;
const GRID_STEP: egui::Vec2 = egui::vec2(750.0, 400.0);

/// Opens `path` as a file node, adds it to its folder and rebuilds the
/// dependency edges. Unreadable or binary files become empty nodes.
/// A file already on the canvas is never opened twice: its existing node id is
/// returned instead. Returns the node id.
pub fn open_file(state: &mut AppState, path: &Path) -> u64 {
    if let Some(id) = find_file_node(state, path) {
        return id;
    }
    let content = read_file_content(path).unwrap_or_default();
    let id = add_file_node(state, path, content);
    state.layout_dirty = true;
    rebuild_edges(state);
    id
}

/// Opens each path that is not already on the canvas and rebuilds the edges
/// once. Unreadable and binary files are skipped. Returns the new node ids.
#[tracing::instrument(level = "info", skip_all, fields(asked = paths.len(), opened = tracing::field::Empty))]
pub fn open_files(state: &mut AppState, paths: &[PathBuf]) -> Vec<u64> {
    let mut open: HashSet<PathBuf> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| n.path.clone())
        .collect();
    let folders_before: HashSet<u64> = state.node_store.folder_nodes.keys().copied().collect();
    let mut ids = Vec::new();
    for path in paths {
        if !open.insert(path.clone()) {
            continue;
        }
        match read_file_content(path) {
            Ok(content) => ids.push(add_file_node(state, path, content)),
            Err(e) => tracing::debug!(path = %path.display(), error = %e, "file skipped"),
        }
    }
    if !ids.is_empty() {
        let mut new_folders: Vec<u64> = state
            .node_store
            .folder_nodes
            .keys()
            .copied()
            .filter(|id| !folders_before.contains(id))
            .collect();
        new_folders.sort();
        state.last_opened_folders = new_folders;
        state.layout_dirty = true;
        rebuild_edges(state);
    }
    tracing::Span::current().record("opened", ids.len());
    ids
}

/// Opens many files at once (Open all, a folder scope, folders with
/// changes): like [`open_files`], then the folders it created at the
/// collapse depth start collapsed when "Open with collapsed folders by
/// default" is on.
pub fn open_files_in_bulk(state: &mut AppState, paths: &[PathBuf]) -> Vec<u64> {
    state.last_opened_folders.clear();
    let ids = open_files(state, paths);
    let new_folders = std::mem::take(&mut state.last_opened_folders);
    crate::folder_actions::collapse_new_folders(state, &new_folders, ids.len());
    ids
}

/// Opens every text file of the loaded folder (Ctrl+Shift+O), honoring the
/// same skip rules as the file tree. Returns the new node ids.
pub fn open_all_files(state: &mut AppState) -> Vec<u64> {
    let Some(dir) = state.loaded_dir.clone() else {
        return Vec::new();
    };
    let tree = match load_directory_filtered(&dir, &dir, state.settings.show_dot_folders, &state.ignore_set()) {
        Ok(tree) => tree,
        Err(e) => {
            tracing::error!(dir = %dir.display(), error = %e, "folder not loaded");
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    collect_files(&tree, &mut paths);
    open_files_in_bulk(state, &paths)
}

/// Opens the text files in a Workspace folder and all of its descendants.
pub fn open_folder_on_canvas(state: &mut AppState, dir: &Path) -> Vec<u64> {
    let paths: Vec<PathBuf> = folder_text_files(state)
        .iter()
        .filter(|path| path.starts_with(dir))
        .cloned()
        .collect();
    open_files_in_bulk(state, &paths)
}

/// Closes a folder subtree on the canvas only; nothing is deleted from disk.
pub fn remove_folder_from_canvas(state: &mut AppState, dir: &Path) {
    let ids: Vec<u64> = state.node_store.file_nodes.values()
        .filter(|node| node.path.starts_with(dir))
        .map(|node| node.id)
        .collect();
    remove_nodes(state, &ids);
}

fn collect_files(node: &TreeNode, out: &mut Vec<PathBuf>) {
    match node {
        TreeNode::File { path, .. } => out.push(path.clone()),
        TreeNode::Dir { children, .. } => {
            for child in children {
                collect_files(child, out);
            }
        }
    }
}

fn add_file_node(state: &mut AppState, path: &Path, content: String) -> u64 {
    let count = state.node_store.file_nodes.len();
    let position = egui::pos2(
        (count % GRID_COLUMNS) as f32 * GRID_STEP.x,
        (count / GRID_COLUMNS) as f32 * GRID_STEP.y,
    );
    let file_id = state.node_store.add_file(path.to_path_buf(), content, position);
    // A file the user placed before comes back where they put it.
    if let Some(pinned) = state.pins.get(path)
        && let Some(node) = state.node_store.get_file_mut(file_id)
    {
        node.position = pinned;
        node.pinned = true;
    }
    let files = &state.settings.files;
    if let Some(node) = state.node_store.get_file_mut(file_id) {
        collapse_if_long(node, files.collapse_long, files.long_max_lines);
    }

    if let Some(parent_dir) = path.parent() {
        let folder_id = find_or_create_folder(state, parent_dir);
        if let Some(folder) = state.node_store.get_folder_mut(folder_id)
            && !folder.children_ids.contains(&file_id)
        {
            folder.children_ids.push(file_id);
        }
        // Directories between the loaded folder and this one get a folder too,
        // so nested boxes show the whole path (v2: `src` ⊃ `analysis` ⊃ `lsp`).
        if let Some(root) = state.loaded_dir.clone() {
            for dir in parent_dir.ancestors().skip(1) {
                if dir == root || !dir.starts_with(&root) {
                    break;
                }
                find_or_create_folder(state, dir);
            }
        }
    }
    file_id
}

fn find_or_create_folder(state: &mut AppState, dir: &Path) -> u64 {
    let existing = state
        .node_store
        .folder_nodes
        .values()
        .find(|folder| folder.path == dir)
        .map(|folder| folder.id);
    existing.unwrap_or_else(|| state.node_store.add_folder(dir.to_path_buf(), 0))
}

/// Removes every node, folder, edge and the selection from the canvas.
/// The editor command to open files with: Settings, else `$VISUAL`, else
/// `$EDITOR`, split into program and arguments.
pub fn editor_command(state: &AppState) -> Option<Vec<String>> {
    let command = if state.settings.editor_command.trim().is_empty() {
        std::env::var("VISUAL").ok().filter(|v| !v.trim().is_empty()).or_else(|| std::env::var("EDITOR").ok())?
    } else {
        state.settings.editor_command.clone()
    };
    let parts: Vec<String> = command.split_whitespace().map(str::to_owned).collect();
    (!parts.is_empty()).then_some(parts)
}

/// Opens `path` in the editor (Workspace → Open in editor). The editor runs
/// detached; an error says why it could not start.
pub fn open_in_editor(state: &AppState, path: &Path) -> Result<(), String> {
    let parts = editor_command(state).ok_or("No editor: set one in Settings or $EDITOR")?;
    std::process::Command::new(&parts[0])
        .args(&parts[1..])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start {}: {e}", parts[0]))
}

/// Follows a `cc://` link of an Agent note: opens the file or folder on the
/// canvas and jumps to the line; a symbol link also pins the symbol.
pub fn follow_link(state: &mut AppState, link: &crate::agent_notes::CcLink) {
    use crate::agent_notes::CcLink;
    match link {
        CcLink::File(path) => {
            focus_location(state, path, 0);
        }
        CcLink::Folder(dir) => {
            open_folder_on_canvas(state, dir);
        }
        CcLink::Symbol { path, line, column } => {
            let id = focus_location(state, path, *line);
            let byte = state
                .node_store
                .get_file(id)
                .and_then(|n| n.content.lines().nth(*line))
                .map_or(*column, |text| text.char_indices().nth(*column).map_or(text.len(), |(i, _)| i));
            crate::ui::symbol_pins::pin(None, state, id, *line, byte, false);
        }
        CcLink::Range { path, start, .. } => {
            focus_location(state, path, start.0);
        }
    }
}

/// The links of one note (or of every note) as canvas targets, in order.
pub fn note_links(state: &AppState, note: Option<u64>) -> Vec<crate::agent_notes::CcLink> {
    let root = state.loaded_dir.as_deref();
    let notes: Vec<&crate::agent_notes::AgentNote> = match note {
        Some(id) => state.notes.get(id).into_iter().collect(),
        None => state.notes.all().iter().collect(),
    };
    notes
        .into_iter()
        .flat_map(|n| crate::agent_notes::links_in(&n.markdown))
        .filter_map(|url| crate::agent_notes::parse_link(&url, root))
        .collect()
}

/// Opens every file and folder the notes link to.
pub fn open_note_targets(state: &mut AppState, note: Option<u64>) -> usize {
    let links = note_links(state, note);
    let mut seen = std::collections::HashSet::new();
    let mut opened = 0;
    for link in links {
        let path = link.path().to_path_buf();
        if !seen.insert(path.clone()) {
            continue;
        }
        match &link {
            crate::agent_notes::CcLink::Folder(dir) => {
                opened += open_folder_on_canvas(state, dir).len();
            }
            _ if path.is_file() => {
                open_file(state, &path);
                opened += 1;
            }
            _ => {}
        }
    }
    opened
}

pub fn clear_canvas(state: &mut AppState) {
    state.git_comparison.invalidate();
    state.top_level_highlights.clear();
    state.node_store.clear();
    state.deps.clear_local_snapshot();
    state.edge_store.clear();
    state.selection.clear();
}

/// Removes file nodes together with their edges, their folder membership,
/// any folder left empty, and their selection.
pub fn remove_nodes(state: &mut AppState, ids: &[u64]) {
    state.git_comparison.invalidate();
    let removed: HashSet<u64> = ids.iter().copied().collect();
    for &id in ids {
        state.top_level_highlights.remove(&id);
        for edge_id in state.edge_store.edges_for_node(id) {
            state.edge_store.remove(edge_id);
        }
        state.node_store.remove_node(id);
        state.selection.remove_node(id);
    }

    // A folder stays while any open file still lives under it, so the
    // intermediate folders of a nested path survive until it is emptied.
    let remaining: Vec<PathBuf> =
        state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
    let mut empty_folders = Vec::new();
    for folder in state.node_store.folder_nodes.values_mut() {
        folder.children_ids.retain(|child| !removed.contains(child));
        if !remaining.iter().any(|p| p.starts_with(&folder.path)) {
            empty_folders.push(folder.id);
        }
    }
    for id in empty_folders {
        state.node_store.remove_node(id);
    }
    if !ids.is_empty() {
        state.layout_dirty = true;
        if let Some(root) = &state.loaded_dir {
            let index = workspace_index(state);
            state.deps.set_workspace_index(index);
            let files: Vec<_> = state.node_store.file_nodes.values()
                .map(|node| (node.path.as_path(), node.content.as_str()))
                .collect();
            state.deps.refresh_local_snapshot(root, &files);
        } else {
            state.deps.clear_local_snapshot();
        }
    }
    apply_dependency_edges(state);
}

/// Lays the canvas out with the Layout panel settings, keeping the primary
/// selection where it is on screen: the view, and a pending jump to a
/// location, move with it.
pub fn apply_layout_keeping_selection(state: &mut AppState) {
    let anchor = state.selection.primary;
    let before = anchor.and_then(|id| state.node_store.get_file(id)).map(|n| n.position);
    let input = state.layout_input();
    crate::layout::hierarchical::apply_layout(
        &mut state.node_store,
        &state.edge_store,
        &input,
    );
    state.layout_dirty = false;
    let after = anchor.and_then(|id| state.node_store.get_file(id)).map(|n| n.position);
    if let (Some(before), Some(after)) = (before, after) {
        let delta = after - before;
        state.viewport.offset -= delta;
        if let Some(focus) = state.pending_focus.as_mut() {
            *focus += delta;
        }
    }
}

/// Pins what the user moved: a file where it is, or every file of a folder
/// (a folder moves its files). The position goes into the project's pins.
pub fn pin_moved(state: &mut AppState, id: u64) {
    let ids: Vec<u64> = if state.node_store.get_file(id).is_some() {
        vec![id]
    } else if let Some(folder) = state.node_store.get_folder(id) {
        let path = folder.path.clone();
        state.node_store.file_nodes.values().filter(|file| file.path.starts_with(&path)).map(|file| file.id).collect()
    } else {
        return;
    };
    for id in ids {
        if let Some(file) = state.node_store.get_file_mut(id) {
            file.pinned = true;
            state.pins.pin(&file.path, file.position);
        }
    }
}

/// Lets the layout place the selected files again: a selected file loses its
/// pin, and so does every file of a selected folder. Returns how many were
/// unpinned.
pub fn unpin_selected(state: &mut AppState) -> usize {
    let folders: Vec<PathBuf> =
        state.selection.selected_ids().filter_map(|id| state.node_store.get_folder(id)).map(|folder| folder.path.clone()).collect();
    let selected: HashSet<u64> = state.selection.selected_ids().collect();
    let mut unpinned = 0;
    for file in state.node_store.file_nodes.values_mut() {
        let chosen = selected.contains(&file.id) || folders.iter().any(|folder| file.path.starts_with(folder));
        if chosen && file.pinned {
            file.pinned = false;
            state.pins.unpin(&file.path);
            unpinned += 1;
        }
    }
    if unpinned > 0 {
        apply_layout_keeping_selection(state);
    }
    unpinned
}

/// What is on the canvas now, to bring back when the project is opened
/// again; `None` without a project.
pub fn capture_session(state: &AppState) -> Option<crate::layout::pins::Session> {
    let root = state.loaded_dir.as_deref()?;
    let mut open: Vec<String> =
        state.node_store.file_nodes.values().filter_map(|file| crate::layout::pins::relative_to(root, &file.path)).collect();
    open.sort();
    let view = &state.viewport;
    // Where the camera is going, not a frame of the way there.
    let offset = view.pan_target.unwrap_or(view.offset);
    Some(crate::layout::pins::Session { open, offset: [offset.x, offset.y], zoom: view.target_zoom, level: state.canvas_mode().name().to_owned() })
}

/// Opens the files of the remembered session and puts the camera and the
/// detail level back. Returns how many files it opened.
pub fn restore_session(state: &mut AppState) -> usize {
    let Some(session) = state.pins.session().cloned() else { return 0 };
    let paths: Vec<PathBuf> = session.open.iter().filter_map(|relative| state.pins.absolute(relative)).collect();
    let opened = open_files(state, &paths).len();
    if let Some(level) = crate::canvas::semantic::CanvasMode::from_name(&session.level)
        .or_else(|| session.level.eq_ignore_ascii_case("classic").then_some(CanvasMode::Code)) {
        state.settings.canvas_mode = level;
    }
    if session.zoom.is_finite() && session.zoom > 0.0 && session.offset.iter().all(|v| v.is_finite()) {
        let view = &mut state.viewport;
        (view.zoom, view.target_zoom) = (session.zoom, session.zoom);
        view.offset = egui::vec2(session.offset[0], session.offset[1]);
        (view.pan_target, view.zoom_center) = (None, None);
        // The camera is where it was left: do not fit the view to the files.
        state.pending_fit = false;
    }
    opened
}

/// Forgets every position the user gave and lays the files out again.
pub fn reset_manual_positions(state: &mut AppState) {
    state.pins.clear();
    for file in state.node_store.file_nodes.values_mut() {
        file.pinned = false;
    }
    apply_layout_keeping_selection(state);
}

/// Reads the relations between constructs from the edges, again only when the
/// edges or the text of a file have changed since the last time. Reading the
/// constructs of a project takes a while, so the app only asks for it at the
/// semantic levels, where the wires and the context bar use it.
pub fn refresh_relations(state: &mut AppState) {
    let stamp = relations_stamp(state);
    if state.relations_stamp == Some(stamp) {
        return;
    }
    let span = tracing::debug_span!("refresh_relations", edges = state.edge_store.len(), relations = tracing::field::Empty).entered();
    let root = state.loaded_dir.clone();
    // The files the edges mention, read several at a time.
    let mentioned: HashSet<u64> = state.edge_store.relation_edges().flat_map(|e| [e.source_node, e.target_node]).collect();
    let jobs: Vec<crate::model::Job<'_>> = mentioned
        .iter()
        .filter_map(|&id| state.node_store.get_file(id))
        .map(|node| crate::model::Job { id: node.id, hash: node.content_hash, path: &node.path, text: &node.content })
        .collect();
    state.constructs.fill(&jobs, root.as_deref());
    let files: HashMap<u64, _> = mentioned.iter().filter_map(|&id| state.constructs.read(id).map(|c| (id, c))).collect();
    let nodes = &state.node_store;
    state.constructs.retain(|id| nodes.get_file(id).is_some());
    state.relations = crate::analysis::relations::RelationIndex::build(state.edge_store.relation_edges(), &|id| files.get(&id).cloned());
    state.relations_stamp = Some(stamp);
    span.record("relations", state.relations.len());
}

/// What `state.relations` would be built from now: the edge revision and a
/// fingerprint of the open files' texts.
fn relations_stamp(state: &AppState) -> (u64, u64) {
    let fingerprint = state
        .node_store
        .file_nodes
        .values()
        .fold(0u64, |acc, node| acc ^ node.id.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ node.content_hash.rotate_left(17));
    (state.edge_store.revision(), fingerprint)
}

/// The relations being worked out on a worker thread.
pub struct RelationsJob {
    stamp: (u64, u64),
    receiver: std::sync::mpsc::Receiver<RelationsDone>,
}

struct RelationsDone {
    /// Constructs read for files the cache did not have: id, text hash, constructs.
    read: Vec<(u64, u64, std::sync::Arc<crate::model::FileConstructs>)>,
    relations: crate::analysis::relations::RelationIndex,
}

/// [`refresh_relations`] for the frame: the constructs the cache lacks are
/// read and the index is built on a worker thread, and the frame only takes
/// the result in. Until it arrives, `state.relations` stays what it was. The
/// first time a folder's files are open the constructs of all of them are
/// read, which takes about half a second in a release build; while a folder
/// is indexed the edges change on many frames and each change rebuilds the
/// index. `repaint` is woken when the worker is done. Returns whether a
/// worker is still running, for the caller to check back.
pub fn refresh_relations_in_background(state: &mut AppState, repaint: Option<egui::Context>) -> bool {
    if let Some(job) = &state.relations_job {
        match job.receiver.try_recv() {
            Ok(done) => {
                let stamp = job.stamp;
                state.relations_job = None;
                for (id, hash, constructs) in done.read {
                    // A file whose text changed meanwhile is read again later.
                    if state.node_store.get_file(id).is_some_and(|node| node.content_hash == hash) {
                        state.constructs.insert(id, hash, constructs);
                    }
                }
                let nodes = &state.node_store;
                state.constructs.retain(|id| nodes.get_file(id).is_some());
                state.relations = done.relations;
                state.relations_stamp = Some(stamp);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                crate::telemetry::worker_lost("relations");
                state.relations_job = None;
            }
        }
    }
    let stamp = relations_stamp(state);
    if state.relations_stamp == Some(stamp) {
        return false;
    }
    let root = state.loaded_dir.clone();
    let mentioned: HashSet<u64> = state.edge_store.relation_edges().flat_map(|e| [e.source_node, e.target_node]).collect();
    let mut known = HashMap::new();
    let mut missing = Vec::new();
    for node in mentioned.iter().filter_map(|&id| state.node_store.get_file(id)) {
        match state.constructs.current(node.id, node.content_hash) {
            Some(constructs) => {
                known.insert(node.id, constructs);
            }
            None => {
                let relative = root.as_deref().and_then(|root| node.path.strip_prefix(root).ok()).unwrap_or(&node.path);
                missing.push((node.id, node.content_hash, relative.to_path_buf(), node.content.clone()));
            }
        }
    }
    let edges: Vec<crate::edges::edge_store::Edge> = state.edge_store.relation_edges().cloned().collect();
    let (sender, receiver) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("relations".into()).spawn(move || {
        use rayon::prelude::*;
        let span = tracing::debug_span!(
            "refresh_relations",
            edges = edges.len(),
            read = missing.len(),
            relations = tracing::field::Empty
        )
        .entered();
        let read: Vec<_> = {
            let _read = (!missing.is_empty()).then(|| tracing::debug_span!("read constructs", files = missing.len()).entered());
            missing
                .into_par_iter()
                .map(|(id, hash, relative, text)| (id, hash, std::sync::Arc::new(crate::model::FileConstructs::new(&relative, &text))))
                .collect()
        };
        for (id, _, constructs) in &read {
            known.insert(*id, constructs.clone());
        }
        let relations = crate::analysis::relations::RelationIndex::build(&edges, &|id| known.get(&id).cloned());
        span.record("relations", relations.len());
        drop(span);
        if sender.send(RelationsDone { read, relations }).is_ok()
            && let Some(repaint) = repaint
        {
            repaint.request_repaint();
        }
    });
    match spawned {
        Ok(_) => {
            state.relations_job = Some(RelationsJob { stamp, receiver });
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "no relations worker; building on the UI thread");
            refresh_relations(state);
            false
        }
    }
}

/// Chooses the semantic detail level and shows it at the level's preset zoom.
/// What the user is looking at stays where it is on screen: the point under
/// `pointer` when given, else the selected symbol or file when it is in view,
/// else the center of the canvas.
///
/// The canvas does it next frame, where the cards are known: the selected
/// card stays where it is rather than the middle of its file. A level that
/// lays the files out at another shape (Module and Code draw them as their
/// cards) lays them out again, and puts the construct under that point back
/// where it was on screen.
pub fn set_detail_level(state: &mut AppState, level: CanvasMode, pointer: Option<egui::Pos2>) {
    let from = state.settings.canvas_mode;
    state.settings.canvas_mode = level;
    let rect = if state.canvas_rect.is_positive() {
        state.canvas_rect
    } else {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
    };
    let at = pointer
        .or_else(|| selection_screen_anchor(state).filter(|at| rect.contains(*at)))
        .unwrap_or_else(|| rect.center());
    // The first level chosen since the last frame says what the files are
    // drawn as now, to read what is under the point.
    let from = state.pending_reframe.map_or(from, |pending| pending.from);
    state.pending_reframe = Some(crate::state::Reframe { at, zoom: level.preset_zoom(), from, pointer: pointer.is_some() });
}

/// Puts back the pins of the shape the files are laid out at now: a file
/// pinned at that shape goes where it was pinned, the others are free.
pub fn apply_pins_of_shape(state: &mut AppState, shape: crate::nodes::file_node::Shape) {
    state.pins.set_shape(shape);
    for file in state.node_store.file_nodes.values_mut() {
        match state.pins.get(&file.path) {
            Some(position) => (file.position, file.pinned) = (position, true),
            None => file.pinned = false,
        }
    }
}

/// Where the selected symbol (its first line) or file is on screen now.
fn selection_screen_anchor(state: &AppState) -> Option<egui::Pos2> {
    let font_size = state.settings.font_size;
    let (id, line) = match state.selection.symbols().first() {
        Some(symbol) => (symbol.node_id, Some(symbol.span.start)),
        None => (state.selection.primary?, None),
    };
    let node = state.node_store.get_file(id)?;
    let rect = node.world_rect(state.settings.node_width, font_size);
    let y = line
        .and_then(|line| node.line_anchor_y(line, font_size))
        .unwrap_or(rect.center().y);
    Some(state.viewport.world_to_screen(egui::pos2(rect.center().x, y)))
}

/// Brings the point of the world under `screen_point` to the middle of the
/// canvas, without changing the zoom; it glides there with Smooth Transition.
pub fn center_on_screen_point(state: &mut AppState, screen_point: egui::Pos2) {
    let world = state.viewport.screen_to_world(screen_point);
    center_on_world_point(state, world);
}

/// Brings `world` to the middle of the canvas (of the part of it the
/// floating trace tray does not cover), without changing the zoom.
pub fn center_on_world_point(state: &mut AppState, world: egui::Pos2) {
    let rect = if state.canvas_rect.is_positive() {
        // The middle of what the trace tray leaves in view.
        state.above_tray(state.canvas_rect, state.canvas_rect.left(), state.canvas_rect.right())
    } else {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
    };
    let vp = &mut state.viewport;
    vp.zoom_center = None;
    let target = rect.center().to_vec2() / vp.zoom - world.to_vec2();
    if state.settings.lsp.smooth_transition {
        vp.pan_target = Some(target);
    } else {
        vp.pan_target = None;
        vp.offset = target;
    }
}

/// One level up or down from the current one.
pub fn step_detail_level(state: &mut AppState, more: bool) {
    let current = state.canvas_mode();
    let next = if more { current.more_detail() } else { current.less_detail() };
    if let Some(next) = next {
        set_detail_level(state, next, None);
    }
}

/// Shows line `line` (0-based) of `path`: opens the file if it is not on the
/// canvas, makes it the only selection, marks the line as the LSP target and
/// asks the canvas to center on it next frame. Returns the node id.
pub fn focus_location(state: &mut AppState, path: &Path, line: usize) -> u64 {
    let id = find_file_node(state, path).unwrap_or_else(|| open_file(state, path));
    focus_open_file(state, id, Some(line));
    id
}

/// Follows an indexed edge without opening new files or inventing line evidence.
pub fn focus_dependency_endpoint(state: &mut AppState, id: u64, line: Option<usize>) {
    let Some(node) = state.node_store.get_file(id) else {
        return;
    };
    let line = line.filter(|&line| line < node.line_count);
    if line.is_some_and(|line| line >= node.code_lines()) {
        expand_file(state, id);
    }
    let mut folders = Vec::new();
    let mut parent = state.node_store.file_folder(id);
    while let Some(folder) = parent {
        if state.node_store.get_folder(folder).is_some_and(|node| node.collapsed) {
            folders.push(folder);
        }
        parent = state.node_store.folder_parent(folder);
    }
    if !folders.is_empty() {
        crate::folder_actions::set_many(state, &folders, false);
    }
    focus_open_file(state, id, line);
}

/// Brings line `line` (0-based) of file node `id` to the middle of the canvas
/// and marks it, the way a reference jump does, but without changing the zoom,
/// the detail level or the selection: it is for looking around, not for
/// reading. A line past the ones the node shows opens the node's code; a
/// collapsed folder around it opens.
pub fn pan_to_line(state: &mut AppState, id: u64, line: usize) {
    let Some(node) = state.node_store.get_file(id) else { return };
    let line = line.min(node.line_count.saturating_sub(1));
    if line >= node.code_lines() {
        expand_file(state, id);
    }
    let mut folders = Vec::new();
    let mut parent = state.node_store.file_folder(id);
    while let Some(folder) = parent {
        if state.node_store.get_folder(folder).is_some_and(|node| node.collapsed) {
            folders.push(folder);
        }
        parent = state.node_store.folder_parent(folder);
    }
    if !folders.is_empty() {
        crate::folder_actions::set_many(state, &folders, false);
    }
    state.lsp.target = Some(LineHighlight { node_id: id, start_line: line, end_line: line });
    let Some(node) = state.node_store.get_file(id) else { return };
    let font_size = state.settings.font_size;
    let rect = node.world_rect(state.settings.node_width, font_size);
    let shown = line.min(node.visible_lines().saturating_sub(1));
    let y = node.line_anchor_y(shown, font_size).unwrap_or(rect.center().y);
    center_on_world_point(state, egui::pos2(rect.center().x, y));
}

fn focus_open_file(state: &mut AppState, id: u64, line: Option<usize>) {
    state.selection.select(id);
    state.lsp.target = line.map(|line| LineHighlight {
        node_id: id,
        start_line: line,
        end_line: line,
    });
    if let Some(node) = state.node_store.get_file(id) {
        let font_size = state.settings.font_size;
        let rect = node.world_rect(state.settings.node_width, font_size);
        let y = line.map_or(rect.top() + crate::nodes::file_node::HEADER_HEIGHT / 2.0, |line| {
            // Lines past the visible ones aim at the last row.
            let shown = line.min(node.visible_lines().saturating_sub(1));
            node.line_anchor_y(shown, font_size).unwrap_or(rect.center().y)
        });
        state.pending_focus = Some(egui::pos2(rect.center().x, y));
    }
}

/// The node showing `path`, also when one of the two paths goes through a
/// symlink (language servers report canonical paths).
fn find_file_node(state: &AppState, path: &Path) -> Option<u64> {
    let nodes = &state.node_store.file_nodes;
    if let Some(node) = nodes.values().find(|n| n.path == path) {
        return Some(node.id);
    }
    let canonical = std::fs::canonicalize(path).ok()?;
    nodes
        .values()
        .find(|n| std::fs::canonicalize(&n.path).is_ok_and(|p| p == canonical))
        .map(|n| n.id)
}

/// Analyses the local imports of the open files again, against the folder's
/// current files, and redraws the edges. The language servers are not asked.
pub fn refresh_local_links(state: &mut AppState) {
    let Some(root) = state.loaded_dir.clone() else {
        return;
    };
    let index = workspace_index(state);
    state.deps.set_workspace_index(index);
    let files: Vec<(&Path, &str)> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| (n.path.as_path(), n.content.as_str()))
        .collect();
    state.deps.refresh_local_snapshot(&root, &files);
    apply_dependency_edges(state);
}

/// Hands the open file nodes to the dependency indexer, which asks their
/// language servers in the background, and redraws the edges known so far.
/// New edges arrive through [`poll_lsp`].
#[tracing::instrument(level = "debug", skip_all, fields(files = state.node_store.file_nodes.len()))]
pub fn rebuild_edges(state: &mut AppState) {
    profiling::function_scope!();
    state.git_comparison.invalidate();
    let Some(root) = state.loaded_dir.clone() else {
        return;
    };
    let index = workspace_index(state);
    state.deps.set_workspace_index(index);
    let files: Vec<(&Path, &str)> = state
        .node_store
        .file_nodes
        .values()
        .map(|n| (n.path.as_path(), n.content.as_str()))
        .collect();
    state.deps.rebuild(&mut state.lsp.manager, &root, &files);
    apply_dependency_edges(state);
}

/// Hands the language servers' answers to the LSP tab and the dependency
/// indexer, and updates the edges when the indexer learned something. Called
/// every frame.
pub fn poll_lsp(state: &mut AppState) {
    crate::analysis::lsp::environment::sync_enabled(state.settings.lsp.load_project_env);
    state.deps.set_hold_until_ready(state.settings.lsp.wait_for_indexing);
    for (server, result) in state.lsp.installer.take_finished() {
        match result {
            Ok(()) => {
                // Servers that failed to start for lack of a command start now.
                state.lsp.manager.restart_servers();
                state.lsp.retry_failed_symbols();
                crate::ui::toast::push(state, format!("{} language server installed", server.name()));
            }
            Err(e) => crate::ui::toast::push(
                state,
                format!("Could not install the {} language server: {e}", server.name()),
            ),
        }
    }
    let part = crate::probe::scope("lsp: answers");
    for (id, response) in state.lsp.manager.poll() {
        // What the trace tray asked about the construct it is reading.
        let Some(response) = state.reach.receive(id, response) else { continue };
        if let Some(response) = state.lsp.receive(id, response) {
            state.deps.receive(&mut state.lsp.manager, id, response);
        }
    }
    drop(part);
    let part = crate::probe::scope("deps: tick");
    state.deps.tick(&mut state.lsp.manager);
    drop(part);
    auto_open_matches(state);
    crate::importers::finish(state);
    let refreshed = state.changes.poll();
    if let Some(diff) = &mut state.diff {
        diff.poll();
        // The Git status was read again: the file may have changed.
        if refreshed && !diff.loader.is_loading() {
            diff.loader.request();
        }
    }
    let comparison_changed = state.git_comparison.poll();
    if comparison_changed {
        // Also reject direct in-memory content changes made without a rebuild.
        let signature = comparison_input(state).map(|input| input.signature());
        if signature != state.git_comparison.requested_signature {
            state.git_comparison.invalidate();
        }
    }
    if comparison_changed || state.deps.take_changed() {
        apply_dependency_edges(state);
    }
}

/// LSP "Auto Open Matches": once the graph of a pinned symbol arrives, open
/// the files holding its results (at most Max files), once per answer. A
/// hover preview opens nothing; a click that keeps it does.
fn auto_open_matches(state: &mut AppState) {
    let paths = state.lsp.pins.take_auto_open_files();
    if paths.is_empty() || !state.settings.lsp.auto_open_matches {
        return;
    }
    let max = state.settings.lsp.max_files.max(1);
    let open: HashSet<PathBuf> = state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
    let paths: Vec<PathBuf> = paths.into_iter().filter(|p| !open.contains(p) && p.is_file()).take(max).collect();
    if !paths.is_empty() {
        open_files(state, &paths);
    }
}

fn comparison_input(state: &AppState) -> Option<crate::git::comparison::GraphInput> {
    let root = state.loaded_dir.clone()?;
    let nodes = &state.node_store.file_nodes;
    let open = state.deps.open_files(nodes.values().map(|n| (n.path.as_path(), n.content.as_str())));
    Some(crate::git::comparison::GraphInput {
        configs: crate::analysis::dependencies::local::working_configs(&root, &open),
        root,
        files: nodes.values().map(|n| (n.path.clone(), n.content.clone())).collect(),
    })
}

/// No Git commands run here: only a canvas snapshot and worker dispatch.
pub fn refresh_git_comparison(state: &mut AppState) {
    use crate::git::repo::{MAX_FILES, MAX_FILE_BYTES, MAX_TOTAL_BYTES};
    let nodes = &state.node_store.file_nodes;
    if nodes.len() > MAX_FILES || nodes.values().any(|n| n.content.len() > MAX_FILE_BYTES)
        || nodes.values().map(|n| n.content.len()).sum::<usize>() > MAX_TOTAL_BYTES {
        invalidate_git_comparison(state);
        state.git_comparison.status = crate::git::comparison::ComparisonStatus::Error("Comparison limits: 512 files, 2 MiB/file, 32 MiB total.".into());
        return;
    }
    rebuild_edges(state);
    if let Some(input) = comparison_input(state) { state.git_comparison.request(input); }
}

pub fn invalidate_git_comparison(state: &mut AppState) {
    state.git_comparison.invalidate();
    apply_dependency_edges(state);
}

/// Replaces the edges with one per link the indexer knows between open files.
/// Classifies each link as Direct / ReExport / Barrel for the v2-aligned
/// Dependency Edges panel.
#[tracing::instrument(level = "debug", skip_all, fields(edges = tracing::field::Empty))]
fn apply_dependency_edges(state: &mut AppState) {
    use crate::edges::edge_store::NameSpan;

    // Explicit and polled refreshes both publish the latest indexer state.
    state.deps.take_changed();
    let _whole = crate::probe::scope("apply_dependency_edges");
    let part = crate::probe::scope("deps: open files");
    let nodes = &state.node_store.file_nodes;
    let open = state.deps.open_files(nodes.values().map(|n| (n.path.as_path(), n.content.as_str())));
    let ids: HashMap<&Path, u64> = nodes.values().map(|n| (n.path.as_path(), n.id)).collect();
    drop(part);

    let part = crate::probe::scope("deps: links");
    let mut links = state.deps.links(&open);
    drop(part);
    let _part = crate::probe::scope("deps: edge store");
    let mut changes: Vec<_> = links.iter().map(|l| state.git_comparison.diff.as_ref().map(|d| d.state_for(l)).unwrap_or_default()).collect();
    // The kind of each link was decided by the local analysis; links that no
    // longer exist (a Git comparison) keep the one they had in the baseline.
    let mut kinds: Vec<_> = links.iter().map(|link| link.kind).collect();
    if let Some(diff) = &state.git_comparison.diff {
        changes.extend(diff.deleted.iter().map(|_| crate::edges::edge_store::EdgeChange::Deleted));
        kinds.extend(diff.deleted.iter().map(|link| link.kind));
        links.extend(diff.deleted.iter().cloned());
    }

    state.edge_store.clear();
    for ((link, kind), change) in links.into_iter().zip(kinds).zip(changes) {
        if let (Some(&src), Some(&tgt)) = (ids.get(link.source.as_path()), ids.get(link.target.as_path())) {
            let deleted = change == crate::edges::edge_store::EdgeChange::Deleted;
            let name_span = link.name_span.filter(|_| !deleted).map(|(line, start, end)| NameSpan {
                line,
                start_byte: start,
                end_byte: end,
            });
            let source_name_span = link.source_name_span.filter(|_| !deleted).map(|(line, start_byte, end_byte)| NameSpan {
                line, start_byte, end_byte,
            });
            let id = state.edge_store.add_full(
                src,
                tgt,
                Some(link.label),
                link.source_label,
                (!deleted).then_some(link.usage),
                (!deleted).then_some(link.definition),
                name_span,
                source_name_span,
                kind,
            );
            state.edge_store.set_relationship(id, link.relationship);
            state.edge_store.set_evidence(id, link.evidence);
            state.edge_store.set_change(id, change);
        }
    }
    tracing::Span::current().record("edges", state.edge_store.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::file_node::{line_height, CODE_PADDING, HEADER_HEIGHT};

    #[test]
    fn a_saved_classic_session_restores_as_code() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = state_in(dir.path());
        state.pins = crate::layout::pins::PinStore::for_root(dir.path(), None);
        state.pins.set_session(Some(crate::layout::pins::Session {
            open: Vec::new(),
            offset: [12.0, 30.0],
            zoom: 0.6,
            level: "classic".into(),
        }));
        state.settings.canvas_mode = CanvasMode::Package;

        assert_eq!(restore_session(&mut state), 0);
        assert_eq!(state.canvas_mode(), CanvasMode::Code);
        assert_eq!(state.viewport.zoom, 0.6);
    }

    #[test]
    fn git_refresh_rejects_oversized_canvas_before_spawning_or_rebuilding() {
        let mut state = AppState { loaded_dir: Some("/p".into()), ..Default::default() };
        state.node_store.add_file("/p/large.ts".into(), "x".repeat(crate::git::repo::MAX_FILE_BYTES + 1), egui::Pos2::ZERO);
        refresh_git_comparison(&mut state);
        assert!(matches!(state.git_comparison.status, crate::git::comparison::ComparisonStatus::Error(_)));
        assert!(!state.git_comparison.is_loading());
        assert!(!state.deps.is_waiting());
    }

    #[test]
    fn top_level_symbols_are_the_root_declarations_without_comments_or_skipped_imports() {
        let src = "use std::fmt;\n// note\nfn a() {\n    let x = 1;\n}\nstruct B;\n";
        let path = Path::new("/p/lib.rs");
        assert_eq!(top_level_symbols(path, src, true), vec![(2, 4), (5, 5)]);
        assert_eq!(top_level_symbols(path, src, false), vec![(0, 0), (2, 4), (5, 5)]);
        assert!(top_level_symbols(Path::new("/p/notes.txt"), src, true).is_empty());
    }

    #[test]
    fn opening_files_is_a_span_that_says_how_many_were_opened() {
        let dir = tempfile::tempdir().unwrap();
        let a = write(dir.path(), "a.rs", "fn a() {}\n");
        let missing = dir.path().join("missing.rs");
        let mut state = state_in(dir.path());
        let (ids, log) = crate::telemetry::capture(|| open_files(&mut state, &[a, missing]));
        assert_eq!(ids.len(), 1);
        let close = log.lines().find(|line| line.contains(r#""message":"close""#) && line.contains(r#""name":"open_files""#));
        let close = close.unwrap_or_else(|| panic!("no closed open_files span in:\n{log}"));
        assert!(close.contains(r#""asked":2"#) && close.contains(r#""opened":1"#), "{close}");
        assert!(close.contains("time.busy"), "the span says how long it took: {close}");
        assert!(log.lines().any(|line| line.contains(r#""level":"DEBUG""#) && line.contains("file skipped") && line.contains("missing.rs")), "{log}");
    }

    #[test]
    fn long_files_open_collapsed_and_expand_all_restores_them() {
        let dir = tempfile::tempdir().unwrap();
        let long = write(dir.path(), "long.rs", &"x\n".repeat(30));
        let short = write(dir.path(), "short.rs", "x\n");
        let mut state = state_in(dir.path());
        state.settings.files.long_max_lines = 10;
        let ids = open_files(&mut state, &[long, short]);
        let collapsed: Vec<bool> = ids.iter().map(|id| state.node_store.get_file(*id).unwrap().collapsed).collect();
        assert_eq!(collapsed, vec![true, false]);
        let node = state.node_store.get_file(ids[0]).unwrap();
        assert_eq!((node.code_lines(), node.visible_lines()), (10, 11), "the first 10 lines and the marker row");
        assert_eq!(collapsed_files(&state), 1);
        // Clicking the marker expands that one file.
        expand_file(&mut state, ids[0]);
        assert_eq!(collapsed_files(&state), 0);
        state.node_store.get_file_mut(ids[0]).unwrap().collapsed = true;
        expand_all_files(&mut state);
        assert_eq!(collapsed_files(&state), 0);
        assert_eq!(state.node_store.get_file(ids[0]).unwrap().visible_lines(), 30);

        state.settings.files.collapse_long = false;
        let other = write(dir.path(), "other.rs", &"x\n".repeat(30));
        let id = open_files(&mut state, &[other])[0];
        assert!(!state.node_store.get_file(id).unwrap().collapsed, "off: opens expanded");
    }

    #[test]
    fn the_long_file_setting_acts_on_the_files_that_are_already_open() {
        let dir = tempfile::tempdir().unwrap();
        let long = write(dir.path(), "long.rs", &"x\n".repeat(30));
        let medium = write(dir.path(), "medium.rs", &"x\n".repeat(15));
        let short = write(dir.path(), "short.rs", "x\n");
        let mut state = state_in(dir.path());
        state.settings.files.collapse_long = false;
        let ids = open_files(&mut state, &[long, medium, short]);
        let shown = |state: &AppState| -> Vec<(bool, usize)> {
            ids.iter().map(|id| state.node_store.get_file(*id).unwrap()).map(|n| (n.collapsed, n.code_lines())).collect()
        };
        assert_eq!(shown(&state), [(false, 30), (false, 15), (false, 1)]);

        // Turning it on collapses the open files longer than Max lines.
        state.settings.files.collapse_long = true;
        state.settings.files.long_max_lines = 20;
        state.layout_dirty = false;
        apply_long_file_setting(&mut state);
        assert_eq!(shown(&state), [(true, 20), (false, 15), (false, 1)]);
        assert!(state.layout_dirty, "the files changed height");

        // Lowering Max lines collapses more of them, and further.
        state.settings.files.long_max_lines = 10;
        apply_long_file_setting(&mut state);
        assert_eq!(shown(&state), [(true, 10), (true, 10), (false, 1)]);

        // Raising it expands the ones that no longer exceed it.
        state.settings.files.long_max_lines = 20;
        apply_long_file_setting(&mut state);
        assert_eq!(shown(&state), [(true, 20), (false, 15), (false, 1)]);

        // Nothing changes: no layout is asked for.
        state.layout_dirty = false;
        apply_long_file_setting(&mut state);
        assert!(!state.layout_dirty);

        // Turning it off expands everything.
        state.settings.files.collapse_long = false;
        apply_long_file_setting(&mut state);
        assert_eq!(shown(&state), [(false, 30), (false, 15), (false, 1)]);
        assert_eq!(collapsed_files(&state), 0);
    }

    #[test]
    fn changed_file_actions_use_the_working_tree_change_set() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let a = write(&root, "a.rs", "x\n");
        let b = write(&root, "b.rs", "x\n");
        let mut state = state_in(&root);
        let a_id = open_files(&mut state, std::slice::from_ref(&a))[0];
        assert!(unchanged_nodes(&state).is_empty(), "unknown changes close nothing");
        state.changes.set_for_test([b.clone()]);
        assert_eq!(unopened_changed_files(&state), vec![b.clone()]);
        assert_eq!(unchanged_nodes(&state), vec![a_id]);
        let opened = open_changed_files(&mut state);
        assert_eq!(opened.len(), 1);
        close_unchanged_files(&mut state);
        let paths: Vec<PathBuf> = state.node_store.file_nodes.values().map(|n| n.path.clone()).collect();
        assert_eq!(paths, vec![b]);
    }

    #[test]
    fn import_neighbours_follow_local_imports_both_ways() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let app = write(&root, "web/app.ts", "import { a } from './a';\nconsole.log(a);\n");
        let a = write(&root, "web/a.ts", "export const a = 1;\n");
        write(&root, "web/unrelated.ts", "export const z = 2;\n");
        let mut state = state_in(&root);
        let a_id = open_files(&mut state, std::slice::from_ref(&a))[0];
        state.selection.select(a_id);
        assert_eq!(import_neighbours(&state, ImportDirection::Importers), vec![app.clone()]);
        assert!(import_neighbours(&state, ImportDirection::Imported).is_empty());

        clear_canvas(&mut state);
        let app_id = open_files(&mut state, std::slice::from_ref(&app))[0];
        state.selection.select(app_id);
        assert_eq!(import_neighbours(&state, ImportDirection::Imported), vec![a]);
    }

    #[test]
    fn top_level_highlight_toggles_for_the_same_selection_and_drops_removed_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(dir.path(), "m.rs", "fn a() {}\nfn b() {}\n");
        let mut state = state_in(dir.path());
        let id = open_files(&mut state, &[f])[0];
        state.selection.select(id);
        toggle_top_level_highlights(&mut state, None);
        assert_eq!(state.top_level_highlights[&id], vec![(0, 0), (1, 1)]);
        toggle_top_level_highlights(&mut state, None);
        assert!(state.top_level_highlights.is_empty());
        toggle_top_level_highlights(&mut state, None);
        remove_nodes(&mut state, &[id]);
        assert!(state.top_level_highlights.is_empty());
    }

    #[test]
    fn selection_symbols_are_parsed_again_only_when_their_inputs_change() {
        let dir = tempfile::tempdir().unwrap();
        let f = write(dir.path(), "m.rs", "use std::fmt;\nfn a() {}\nfn b() {}\n");
        let mut state = state_in(dir.path());
        let id = open_files(&mut state, &[f])[0];
        assert_eq!(top_level_symbol_count(&state), 0);
        assert!(!selection_server_can_look(&state));
        state.selection.select(id);
        state.settings.files.skip_imports = true;
        assert_eq!(top_level_symbol_count(&state), 2);
        assert!(selection_server_can_look(&state));

        // The same inputs: what was kept is answered, nothing is parsed.
        {
            let mut cache = state.selection_symbols_cache.borrow_mut();
            let memo = cache.as_mut().unwrap();
            memo.count = Some(99);
            memo.server_can_look = Some(false);
        }
        assert_eq!(top_level_symbol_count(&state), 99);
        assert!(!selection_server_can_look(&state));

        state.settings.files.skip_imports = false;
        let node = state.node_store.get_file(id).unwrap();
        let with_imports = crate::analysis::symbol_mapping::top_level_tokens(&node.path, &node.content, false).len();
        assert_eq!(top_level_symbol_count(&state), with_imports, "the setting is part of the key");
        assert!(selection_server_can_look(&state));
        state.node_store.replace_content(id, "fn a() {}\n".to_owned());
        assert_eq!(top_level_symbol_count(&state), 1, "the new text is parsed");
    }

    #[test]
    fn relations_worked_out_on_a_worker_are_the_ones_built_in_the_frame() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let app = write(&root, "web/app.ts", "import { a } from './a';\nexport function main() {\n  return a;\n}\n");
        let a = write(&root, "web/a.ts", "export const a = 1;\n");
        let mut state = state_in(&root);
        open_files(&mut state, &[app, a]);
        assert!(state.edge_store.all_edges().count() > 0, "the import is an edge");

        assert!(refresh_relations_in_background(&mut state, None), "a worker started");
        assert!(state.relations_stamp.is_none(), "the frame does not wait for it");
        let started = std::time::Instant::now();
        while refresh_relations_in_background(&mut state, None) {
            assert!(started.elapsed() < std::time::Duration::from_secs(10), "the worker never answered");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let worked_out = state.relations.relations().to_vec();
        assert!(!worked_out.is_empty());
        assert_eq!(state.constructs.len(), 2, "the constructs it read are kept");
        assert!(!refresh_relations_in_background(&mut state, None), "nothing changed: no new worker");

        state.relations_stamp = None;
        state.relations = Default::default();
        refresh_relations(&mut state);
        assert_eq!(state.relations.relations(), worked_out.as_slice());
    }

    fn write(dir: &Path, rel: &str, content: &str) -> PathBuf {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, content).unwrap();
        p
    }

    /// A state for `dir` whose language servers fail to start at once, so
    /// unit tests never spawn a real one (the e2e tests use a fake server).
    fn state_in(dir: &Path) -> AppState {
        let mut state = AppState {
            loaded_dir: Some(dir.to_path_buf()),
            ..Default::default()
        };
        state
            .lsp
            .manager
            .set_launcher(std::sync::Arc::new(|_, _| Err("no server in unit tests".into())));
        state
    }

    #[test]
    fn rebuild_edges_asks_the_language_servers_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let main_rs = write(dir.path(), "src/main.rs", "mod util;\n");
        let mut state = state_in(dir.path());
        state.node_store.add_file(main_rs, "mod util;\n".into(), egui::Pos2::ZERO);

        rebuild_edges(&mut state);
        assert!(state.deps.is_waiting(), "symbols requested");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.deps.is_waiting() {
            assert!(std::time::Instant::now() < deadline, "the indexer never settled");
            poll_lsp(&mut state);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(state.edge_store.all_edges().count(), 0);
        let progress = state.deps.progress(&state.lsp.manager);
        assert_eq!(progress[0].error.as_deref(), Some("no server in unit tests"));
    }

    #[test]
    fn open_file_reads_content_places_on_grid_and_groups_by_folder() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = (0..4)
            .map(|i| write(dir.path(), &format!("src/f{i}.py"), &format!("x = {i}\n")))
            .collect();
        let other = write(dir.path(), "lib/g.py", "");

        let mut state = state_in(dir.path());
        let ids: Vec<u64> = paths.iter().map(|p| open_file(&mut state, p)).collect();
        open_file(&mut state, &other);

        let node = state.node_store.get_file(ids[1]).unwrap();
        assert_eq!(node.content, "x = 1\n");
        assert_eq!(node.position, egui::pos2(GRID_STEP.x, 0.0));
        assert_eq!(
            state.node_store.get_file(ids[3]).unwrap().position,
            egui::pos2(0.0, GRID_STEP.y),
            "fourth file wraps to the next row"
        );

        assert_eq!(state.node_store.folder_nodes.len(), 2);
        let src = state
            .node_store
            .folder_nodes
            .values()
            .find(|f| f.path == dir.path().join("src"))
            .unwrap();
        assert_eq!(src.children_ids, ids);
    }

    #[test]
    fn open_file_keeps_binary_files_as_empty_nodes() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("blob.bin");
        std::fs::write(&bin, b"\0\x01\x02").unwrap();

        let mut state = AppState::default();
        let id = open_file(&mut state, &bin);
        assert_eq!(state.node_store.get_file(id).unwrap().content, "");
    }

    #[test]
    fn open_files_skips_duplicates_already_open_and_binary_files() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");
        let main_rs = write(dir.path(), "src/main.rs", "mod util;\n");
        let util_rs = write(dir.path(), "src/util.rs", "");
        let bin = dir.path().join("src/blob.bin");
        std::fs::write(&bin, b"\0\0").unwrap();

        let mut state = state_in(dir.path());
        let first = open_file(&mut state, &main_rs);
        assert_eq!(open_file(&mut state, &main_rs), first, "reopening reuses the node");
        let ids = open_files(
            &mut state,
            &[main_rs.clone(), util_rs.clone(), util_rs.clone(), bin],
        );

        assert_eq!(ids.len(), 1, "only util.rs is new and readable");
        assert_eq!(state.node_store.file_nodes.len(), 2);
        assert_ne!(first, ids[0]);
    }

    #[test]
    fn focus_location_opens_selects_and_aims_at_the_line() {
        let dir = tempfile::tempdir().unwrap();
        let a = write(dir.path(), "a.rs", "fn a() {}\n");
        let b = write(dir.path(), "b.rs", "\n\nfn b() {}\n");
        let mut state = AppState::default();
        let a_id = open_file(&mut state, &a);
        state.selection.select(a_id);

        let b_id = focus_location(&mut state, &b, 2);
        assert_ne!(a_id, b_id, "b.rs was opened");
        assert_eq!(state.selection.primary, Some(b_id));
        assert_eq!(state.selection.count(), 1);
        assert_eq!(
            state.lsp.target,
            Some(LineHighlight { node_id: b_id, start_line: 2, end_line: 2 })
        );
        let node = state.node_store.get_file(b_id).unwrap();
        let rect = node.world_rect(state.settings.node_width, state.settings.font_size);
        let lh = line_height(state.settings.font_size);
        let focus = state.pending_focus.unwrap();
        assert_eq!(focus.x, rect.center().x);
        assert!((focus.y - (rect.top() + HEADER_HEIGHT + CODE_PADDING + 2.5 * lh)).abs() < 1e-3);

        // An open file is reused, also through a symlinked path.
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert_eq!(focus_location(&mut state, &link.join("a.rs"), 0), a_id);
        assert_eq!(state.node_store.file_nodes.len(), 2);
        assert_eq!(state.selection.primary, Some(a_id));
    }

    #[test]
    fn nested_files_create_their_intermediate_folders_until_removed() {
        let dir = tempfile::tempdir().unwrap();
        let deep = write(dir.path(), "src/analysis/lsp/client.rs", "fn c() {}\n");
        let top = write(dir.path(), "src/main.rs", "fn main() {}\n");
        let mut state = state_in(dir.path());
        let deep_id = open_file(&mut state, &deep);
        let top_id = open_file(&mut state, &top);

        let mut paths: Vec<PathBuf> =
            state.node_store.folder_nodes.values().map(|f| f.path.clone()).collect();
        paths.sort();
        let rel = |p: &str| dir.path().join(p);
        assert_eq!(paths, [rel("src"), rel("src/analysis"), rel("src/analysis/lsp")]);

        // `src/` keeps its own file; the now-empty deep chain goes away.
        remove_nodes(&mut state, &[deep_id]);
        let paths: Vec<PathBuf> =
            state.node_store.folder_nodes.values().map(|f| f.path.clone()).collect();
        assert_eq!(paths, [rel("src")]);
        remove_nodes(&mut state, &[top_id]);
        assert!(state.node_store.folder_nodes.is_empty());
    }

    #[test]
    fn open_all_files_opens_text_files_of_the_loaded_folder() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "src/a.py", "import b\n");
        write(dir.path(), "src/b.py", "");
        write(dir.path(), "README.md", "# hi\n");
        write(dir.path(), "target/out.txt", "build output");
        write(dir.path(), ".hidden/secret.txt", "dot folder");
        std::fs::write(dir.path().join("logo.png"), b"\x89PNG\0").unwrap();

        let mut state = state_in(dir.path());
        state.loaded_dir = None;
        assert!(open_all_files(&mut state).is_empty(), "no folder loaded");

        state.loaded_dir = Some(dir.path().to_path_buf());
        assert_eq!(open_all_files(&mut state).len(), 3);
        let mut names: Vec<&str> = state
            .node_store
            .file_nodes
            .values()
            .map(|n| n.file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["README.md", "a.py", "b.py"]);

        assert!(open_all_files(&mut state).is_empty(), "second run opens nothing new");
    }
}

// -- File nodes panel actions ------------------------------------------------

/// Asks Git which files of the loaded folder changed; the answer arrives
/// through [`poll_lsp`]. `now` is the app time, for the periodic refresh.
pub fn refresh_working_tree_changes(state: &mut AppState, now: f64) {
    state.folder_files_cache.replace(None);
    if let Some(root) = state.loaded_dir.clone() {
        state.changes.request(&root, now);
    }
}

/// What [`apply_fs_changes`] did, for the parts of the app that cache more.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FsApplied {
    /// Open files whose text was replaced.
    pub reloaded: Vec<PathBuf>,
    /// Files or folders appeared or vanished: the file tree must be read again.
    pub tree_stale: bool,
}

/// Makes the canvas follow the disk: open files whose text changed are read
/// again in place, open files that were deleted (or sit in a deleted folder)
/// are closed, and the Git status is asked again. The edges are rebuilt once
/// when any text changed.
pub fn apply_fs_changes(state: &mut AppState, batch: &crate::fs::watcher::WatchBatch) -> FsApplied {
    let mut applied = FsApplied::default();
    if batch.is_empty() {
        return applied;
    }
    let mut grew_or_shrank = false;
    // The folder's files changed: the list local imports resolve against must
    // be read again before anything below uses it.
    state.folder_files_cache.replace(None);
    // A save through a temp file shows up as a created path.
    for path in batch.modified.iter().chain(&batch.created) {
        let Some(id) = find_file_node(state, path) else { continue };
        let Ok(content) = read_file_content(path) else { continue };
        let lines_before = state.node_store.get_file(id).map(|n| n.line_count);
        if state.node_store.replace_content(id, content) {
            state.top_level_highlights.remove(&id);
            grew_or_shrank |= lines_before != state.node_store.get_file(id).map(|n| n.line_count);
            applied.reloaded.push(path.clone());
        }
    }
    let gone: Vec<u64> = state
        .node_store
        .file_nodes
        .values()
        .filter(|n| batch.removed.iter().any(|r| n.path == *r || n.path.starts_with(r)))
        .map(|n| n.id)
        .collect();
    if !gone.is_empty() {
        remove_nodes(state, &gone);
    }
    let config_changed = batch.modified.iter().chain(&batch.created).chain(&batch.removed)
        .any(|path| path.file_name().and_then(|n| n.to_str()).is_some_and(crate::analysis::dependencies::local::is_config_name));
    applied.tree_stale = !batch.created.is_empty() || !batch.removed.is_empty();
    if applied.tree_stale {
        // The remembered links answered for the files that existed then.
        state.deps.forget_local_analyses();
    }
    if !applied.reloaded.is_empty() || config_changed {
        if grew_or_shrank {
            state.layout_dirty = true;
        }
        rebuild_edges(state);
    } else if applied.tree_stale {
        // A file appeared or vanished: what an import resolves to may have
        // changed, though no open text did. Only the local links need it.
        refresh_local_links(state);
    }
    // Ask Git again as soon as no request is running.
    state.changes.requested_at = None;
    applied
}

/// Opens the diff window for `path` (a file against Git HEAD).
pub fn open_diff(state: &mut AppState, path: PathBuf) {
    let mut view = crate::ui::diff_view::DiffViewState::open(path);
    view.mode = state.settings.diff.mode;
    state.diff = Some(view);
}

/// Opens the diff of the primary selected file node, when there is one.
/// Opens the diff window for `path` between two commits.
pub fn open_diff_between(state: &mut AppState, path: PathBuf, from: String, to: String) {
    state.diff = Some(crate::ui::diff_view::DiffViewState::open_between(
        path,
        from,
        to,
        state.settings.diff.context,
        state.settings.diff.mode,
    ));
}

pub fn open_diff_of_selection(state: &mut AppState) {
    let path = state.selection.primary.and_then(|id| state.node_store.get_file(id)).map(|n| n.path.clone());
    if let Some(path) = path {
        open_diff(state, path);
    }
}

/// Changed files of the loaded folder that are not on the canvas yet.
pub fn unopened_changed_files(state: &AppState) -> Vec<PathBuf> {
    let Some(root) = state.loaded_dir.as_deref() else {
        return Vec::new();
    };
    let open: HashSet<&Path> = state.node_store.file_nodes.values().map(|n| n.path.as_path()).collect();
    let mut paths: Vec<PathBuf> = state
        .changes
        .paths()
        .filter(|p| p.starts_with(root) && p.is_file() && !open.contains(p.as_path()))
        .cloned()
        .collect();
    paths.sort();
    paths
}

/// Opens every changed file of the folder. Returns the new node ids.
pub fn open_changed_files(state: &mut AppState) -> Vec<u64> {
    let paths = unopened_changed_files(state);
    open_files(state, &paths)
}

/// File nodes whose file has no change against Git HEAD.
pub fn unchanged_nodes(state: &AppState) -> Vec<u64> {
    if !state.changes.is_known() {
        return Vec::new();
    }
    let mut ids: Vec<u64> = state
        .node_store
        .file_nodes
        .values()
        .filter(|n| !state.changes.is_changed(&n.path))
        .map(|n| n.id)
        .collect();
    ids.sort();
    ids
}

/// Removes the file nodes without changes.
pub fn close_unchanged_files(state: &mut AppState) {
    let ids = unchanged_nodes(state);
    remove_nodes(state, &ids);
}

/// Paths of the files of the loaded folder, as the file tree lists them.
/// Read once and cached until the folder or the Git change set refreshes.
pub fn folder_text_files(state: &AppState) -> std::rc::Rc<Vec<PathBuf>> {
    if let Some(cached) = state.folder_files_cache.borrow().as_ref() {
        return cached.clone();
    }
    let mut paths = Vec::new();
    if let Some(dir) = state.loaded_dir.as_deref()
        && let Ok(tree) = load_directory_filtered(dir, dir, state.settings.show_dot_folders, &state.ignore_set())
    {
        collect_files(&tree, &mut paths);
    }
    let paths = std::rc::Rc::new(paths);
    *state.folder_files_cache.borrow_mut() = Some(paths.clone());
    paths
}

/// The folder's files as an index for local import resolution, built from
/// [`folder_text_files`] and kept for as long as that list is the same one.
pub fn workspace_index(state: &AppState) -> std::sync::Arc<crate::analysis::dependencies::WorkspaceIndex> {
    let files = folder_text_files(state);
    if let Some((list, index)) = state.workspace_index_cache.borrow().as_ref()
        && std::rc::Rc::ptr_eq(list, &files)
    {
        return index.clone();
    }
    let index = std::sync::Arc::new(crate::analysis::dependencies::WorkspaceIndex::new(&files));
    *state.workspace_index_cache.borrow_mut() = Some((files, index.clone()));
    index
}

/// The files of the loaded folder with the ignore list not applied (the Search
/// panel's `Ignored` filter); read each time, never cached.
pub fn folder_text_files_unfiltered(state: &AppState) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = state.loaded_dir.as_deref()
        && let Ok(tree) = load_directory_filtered(dir, dir, state.settings.show_dot_folders, &crate::fs::ignore::IgnoreSet::default())
    {
        collect_files(&tree, &mut paths);
    }
    paths
}

/// Which way to follow import links from the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportDirection {
    /// Files whose imports resolve to a selected file.
    Importers,
    /// Files a selected file imports.
    Imported,
}

/// Files of the folder linked to the selected file nodes by an import that
/// resolves locally (decision-27's syntax evidence), not open yet. The
/// folder's links are kept between calls (`crate::folder_imports`); the first
/// call for a folder waits for them.
pub fn import_neighbours(state: &AppState, direction: ImportDirection) -> Vec<PathBuf> {
    neighbours_with(state, direction, |s| Some(crate::folder_imports::import_links(s))).unwrap_or_default()
}

/// [`import_neighbours`] for what is drawn every frame: `None` while the
/// folder's links are worked out for the first time, instead of waiting.
pub fn import_neighbours_if_ready(state: &AppState, direction: ImportDirection) -> Option<Vec<PathBuf>> {
    neighbours_with(state, direction, crate::folder_imports::import_links_if_ready)
}

fn neighbours_with<L>(state: &AppState, direction: ImportDirection, links: L) -> Option<Vec<PathBuf>>
where
    L: FnOnce(&AppState) -> Option<crate::folder_imports::ImportLinks>,
{
    let selected: HashSet<&Path> = state
        .selection
        .selected_ids()
        .filter_map(|id| state.node_store.get_file(id))
        .map(|n| n.path.as_path())
        .collect();
    if selected.is_empty() || state.loaded_dir.is_none() {
        return Some(Vec::new());
    }
    let links = links(state)?;
    let opened: HashSet<&Path> = state.node_store.file_nodes.values().map(|n| n.path.as_path()).collect();
    let mut out: Vec<PathBuf> = links
        .iter()
        .filter_map(|(source, target)| match direction {
            ImportDirection::Importers => selected.contains(target.as_path()).then_some(source),
            ImportDirection::Imported => selected.contains(source.as_path()).then_some(target),
        })
        .filter(|p| !opened.contains(p.as_path()))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    Some(out)
}

/// Opens the files linked to the selection in `direction`.
pub fn open_import_neighbours(state: &mut AppState, direction: ImportDirection) -> Vec<u64> {
    let paths = import_neighbours(state, direction);
    open_files(state, &paths)
}

/// Line ranges (0-based, inclusive) of the top-level declarations of a
/// file: the syntax root's named children, without comments, and without
/// imports when `skip_imports`.
pub fn top_level_symbols(path: &Path, content: &str, skip_imports: bool) -> Vec<(usize, usize)> {
    let Some(tree) = crate::analysis::cst::parse_cst(path, content) else {
        return Vec::new();
    };
    tree.root
        .children
        .iter()
        .filter(|n| n.named && !n.is_error && !n.kind.contains("comment"))
        .filter(|n| !(skip_imports && is_import_kind(&n.kind)))
        .map(|n| (n.start_line, n.end_line))
        .collect()
}

fn is_import_kind(kind: &str) -> bool {
    matches!(
        kind,
        "use_declaration"
            | "extern_crate_declaration"
            | "import_statement"
            | "import_from_statement"
            | "future_import_statement"
            | "import_declaration"
            | "package_clause"
    )
}

/// File nodes › "Highlight top-level symbols": marks the top-level
/// declarations of the selected files, or clears the marks when they are
/// already shown for exactly this selection.
pub fn toggle_top_level_highlights(state: &mut AppState, ctx: Option<&egui::Context>) {
    let mut ids: Vec<u64> = state.selection.selected_ids().collect();
    ids.sort();
    let mut shown: Vec<u64> = state.top_level_highlights.keys().copied().collect();
    shown.sort();
    if !ids.is_empty() && ids == shown {
        state.top_level_highlights.clear();
        state.lsp.pins.clear();
        return;
    }
    state.top_level_highlights.clear();
    let skip_imports = state.settings.files.skip_imports;
    for id in ids {
        if let Some(node) = state.node_store.get_file(id) {
            let ranges = top_level_symbols(&node.path, &node.content, skip_imports);
            state.top_level_highlights.insert(id, ranges);
        }
    }
    pin_top_level_symbols(state, ctx, skip_imports);
}

/// Pins the top-level symbols of the selected files, one after the other
/// (the reference's Highlight top-level symbols fixes them all).
pub fn pin_top_level_symbols(state: &mut AppState, ctx: Option<&egui::Context>, skip_imports: bool) {
    let mut ids: Vec<u64> = state.selection.selected_ids().collect();
    ids.sort();
    state.lsp.pins.clear();
    for id in ids {
        let Some(node) = state.node_store.get_file(id) else { continue };
        let tokens = crate::analysis::symbol_mapping::top_level_tokens(&node.path, &node.content, skip_imports);
        for token in tokens {
            crate::ui::symbol_pins::pin(ctx, state, id, token.line, token.start, true);
        }
    }
}

/// What the top-level symbols of the selected files say, each part worked
/// out when first asked and kept while the selection (id and text hash of
/// each selected file) and the Skip imports setting stay the same. The File
/// nodes panel and the command palette ask every frame.
#[derive(Debug, Clone, Default)]
pub struct SelectionSymbolsMemo {
    key: (Vec<(u64, u64)>, bool),
    count: Option<usize>,
    server_can_look: Option<bool>,
}

fn with_selection_memo<R>(
    state: &AppState,
    f: impl FnOnce(&mut SelectionSymbolsMemo, &[&crate::nodes::file_node::FileNode], bool) -> R,
) -> R {
    let skip_imports = state.settings.files.skip_imports;
    let mut files: Vec<&crate::nodes::file_node::FileNode> =
        state.selection.selected_ids().filter_map(|id| state.node_store.get_file(id)).collect();
    files.sort_by_key(|n| n.id);
    let key = (files.iter().map(|n| (n.id, n.content_hash)).collect::<Vec<_>>(), skip_imports);
    let mut cache = state.selection_symbols_cache.borrow_mut();
    if cache.as_ref().is_none_or(|memo| memo.key != key) {
        *cache = Some(SelectionSymbolsMemo { key, ..Default::default() });
    }
    f(cache.as_mut().expect("set above"), &files, skip_imports)
}

/// How many top-level symbols the selected files have, imports left out when
/// Skip imports says so.
pub fn top_level_symbol_count(state: &AppState) -> usize {
    use crate::analysis::symbol_mapping::top_level_tokens;
    with_selection_memo(state, |memo, files, skip_imports| {
        *memo.count.get_or_insert_with(|| {
            files.iter().map(|n| top_level_tokens(&n.path, &n.content, skip_imports).len()).sum()
        })
    })
}

/// Some selected file has a language server and top-level symbols other than
/// imports to ask it about (`importers::open_importers`). Parses the selected
/// files only up to the first that does.
pub fn selection_server_can_look(state: &AppState) -> bool {
    use crate::analysis::symbol_mapping::top_level_tokens;
    with_selection_memo(state, |memo, files, _| {
        *memo.server_can_look.get_or_insert_with(|| {
            files.iter().any(|n| {
                crate::analysis::lsp::server_for(&n.path).is_some()
                    && !top_level_tokens(&n.path, &n.content, true).is_empty()
            })
        })
    })
}

/// Expands one collapsed long file (a click on its "Long file" row).
pub fn expand_file(state: &mut AppState, id: u64) {
    if let Some(node) = state.node_store.get_file_mut(id)
        && node.collapsed
    {
        node.collapsed = false;
        state.layout_dirty = true;
    }
}

/// Collapses `node` to its first `max_lines` lines when it is longer and
/// the setting is on, and expands it otherwise. Returns whether what the node
/// shows changed.
fn collapse_if_long(node: &mut crate::nodes::file_node::FileNode, collapse_long: bool, max_lines: usize) -> bool {
    let long = collapse_long && node.line_count > max_lines;
    let before = (node.collapsed, node.code_lines());
    node.collapsed = long;
    if long {
        node.shown_lines = max_lines;
    }
    before != (node.collapsed, node.code_lines())
}

/// File nodes › Long Files, applied to the files that are already open: the
/// ones longer than Max lines collapse to their first lines and the Long file
/// row, the others expand. Called when the switch or Max lines changes, so a
/// file the user expanded by hand stays expanded until then.
pub fn apply_long_file_setting(state: &mut AppState) {
    let (collapse_long, max_lines) = (state.settings.files.collapse_long, state.settings.files.long_max_lines);
    let mut changed = false;
    for node in state.node_store.file_nodes.values_mut() {
        changed |= collapse_if_long(node, collapse_long, max_lines);
    }
    if changed {
        state.layout_dirty = true;
    }
}

/// File nodes collapsed by "Collapse long files" (or by hand).
pub fn collapsed_files(state: &AppState) -> usize {
    state.node_store.file_nodes.values().filter(|n| n.collapsed).count()
}

/// "Expand all N collapsed files".
pub fn expand_all_files(state: &mut AppState) {
    for node in state.node_store.file_nodes.values_mut() {
        node.collapsed = false;
    }
    state.layout_dirty = true;
}
