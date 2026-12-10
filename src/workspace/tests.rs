use super::*;
use crate::canvas::semantic::CanvasMode;
use crate::state::AppState;
use crate::ui::lsp_panel::LineHighlight;
use std::path::{Path, PathBuf};
use super::open::GRID_STEP;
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

/// Opens `src/analysis/lsp/client.rs` and `docs/notes.md`, collapses every
/// folder except `src/analysis`, and returns the state, the deep file's id
/// and the folder ids by path relative to `dir`.
fn deep_file_in_collapsed_folders(dir: &Path) -> (AppState, u64, std::collections::HashMap<String, u64>) {
    let deep = write(dir, "src/analysis/lsp/client.rs", "fn c() {}\n\nfn d() {}\n");
    let other = write(dir, "docs/notes.md", "# notes\n");
    let mut state = state_in(dir);
    let deep_id = open_file(&mut state, &deep);
    open_file(&mut state, &other);
    let folders: std::collections::HashMap<String, u64> = state
        .node_store
        .folder_nodes
        .values()
        .map(|f| (f.path.strip_prefix(dir).unwrap().to_string_lossy().into_owned(), f.id))
        .collect();
    let collapse: Vec<u64> = ["src", "src/analysis/lsp", "docs"].iter().map(|p| folders[*p]).collect();
    crate::folder_actions::set_many(&mut state, &collapse, true);
    (state, deep_id, folders)
}

fn collapsed_folders(state: &AppState, folders: &std::collections::HashMap<String, u64>) -> Vec<String> {
    let mut out: Vec<String> = folders
        .iter()
        .filter(|(_, id)| state.node_store.get_folder(**id).is_some_and(|f| f.collapsed))
        .map(|(path, _)| path.clone())
        .collect();
    out.sort();
    out
}

#[test]
fn pan_to_line_opens_the_collapsed_folders_around_the_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, id, folders) = deep_file_in_collapsed_folders(dir.path());
    assert_eq!(collapsed_folders(&state, &folders), ["docs", "src", "src/analysis/lsp"]);

    pan_to_line(&mut state, id, 2);
    assert_eq!(collapsed_folders(&state, &folders), ["docs"]);
    assert_eq!(state.lsp.target, Some(LineHighlight { node_id: id, start_line: 2, end_line: 2 }));
}

#[test]
fn focus_dependency_endpoint_opens_the_collapsed_folders_around_the_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, id, folders) = deep_file_in_collapsed_folders(dir.path());
    assert_eq!(collapsed_folders(&state, &folders), ["docs", "src", "src/analysis/lsp"]);

    focus_dependency_endpoint(&mut state, id, Some(2));
    assert_eq!(collapsed_folders(&state, &folders), ["docs"]);
    assert_eq!(state.selection.primary, Some(id));
    assert_eq!(state.lsp.target, Some(LineHighlight { node_id: id, start_line: 2, end_line: 2 }));
}

#[test]
fn the_folder_file_list_skips_ignored_folders_and_is_cached_and_the_unfiltered_list_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let main = write(dir.path(), "src/main.rs", "fn main() {}\n");
    let app = write(dir.path(), "web/app.ts", "export {};\n");
    let mut state = state_in(dir.path());
    assert!(state.add_ignore_pattern("/web/".into()));

    let listed = folder_text_files(&state);
    assert_eq!(*listed, std::slice::from_ref(&main));
    assert!(std::rc::Rc::ptr_eq(&listed, &folder_text_files(&state)), "read once, then cached");

    let mut all = folder_text_files_unfiltered(&state);
    all.sort();
    assert_eq!(all, [main, app]);
}

// -- Which event drops which derived state (TASK-157, decision-215) ----------
//
// Each derived state is dropped by the events that change its own input: the
// Git comparison by the open texts, the top-level highlights per node, the
// folder file list by the disk and the ignore list, the layout flag by
// geometry. These tests pin both halves: what an event drops, and what it
// keeps because its input did not change.

/// What is still derived from before the event.
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    git_comparison: bool,
    highlighted: Vec<u64>,
    folder_list: bool,
    layout_clean: bool,
}

/// Opens `a.rs` and `b.rs` (two lines each) and marks every derived state:
/// a ready Git comparison, highlights on both files, the folder file list
/// read, the layout clean. Returns the state, the two ids and the list.
fn marked_state(dir: &Path) -> (AppState, u64, u64, std::rc::Rc<Vec<PathBuf>>) {
    let a = write(dir, "a.rs", "fn a() {}\nfn a2() {}\n");
    let b = write(dir, "b.rs", "fn b() {}\nfn b2() {}\n");
    let mut state = state_in(dir);
    let (a_id, b_id) = (open_file(&mut state, &a), open_file(&mut state, &b));
    state.git_comparison.status = crate::git::comparison::ComparisonStatus::Ready;
    state.git_comparison.requested_signature = Some(7);
    state.top_level_highlights.insert(a_id, vec![(0, 0)]);
    state.top_level_highlights.insert(b_id, vec![(0, 0)]);
    let list = folder_text_files(&state);
    state.layout_dirty = false;
    (state, a_id, b_id, list)
}

fn kept(state: &AppState, list: &std::rc::Rc<Vec<PathBuf>>) -> Kept {
    let mut highlighted: Vec<u64> = state.top_level_highlights.keys().copied().collect();
    highlighted.sort();
    Kept {
        git_comparison: state.git_comparison.status == crate::git::comparison::ComparisonStatus::Ready
            && state.git_comparison.requested_signature == Some(7),
        highlighted,
        folder_list: state.folder_files_cache.borrow().as_ref().is_some_and(|now| std::rc::Rc::ptr_eq(now, list)),
        layout_clean: !state.layout_dirty,
    }
}

#[test]
fn closing_a_file_drops_the_comparison_its_highlights_and_the_layout_but_not_the_folder_list() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, a, b, list) = marked_state(dir.path());
    remove_nodes(&mut state, &[a]);
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: false, highlighted: vec![b], folder_list: true, layout_clean: false }
    );
}

#[test]
fn clearing_the_canvas_drops_the_comparison_and_every_highlight_but_not_the_folder_list_or_the_layout() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, _, list) = marked_state(dir.path());
    clear_canvas(&mut state);
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: false, highlighted: vec![], folder_list: true, layout_clean: true }
    );
}

#[test]
fn rebuilding_the_edges_drops_the_comparison_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, a, b, list) = marked_state(dir.path());
    rebuild_edges(&mut state);
    let mut both = vec![a, b];
    both.sort();
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: false, highlighted: both, folder_list: true, layout_clean: true }
    );
}

#[test]
fn a_file_saved_with_the_same_line_count_drops_the_comparison_its_highlights_and_the_folder_list() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, a, b, list) = marked_state(dir.path());
    let path = write(dir.path(), "a.rs", "fn a() {}\nfn changed() {}\n");
    let batch = crate::fs::watcher::WatchBatch { modified: vec![path], ..Default::default() };
    apply_fs_changes(&mut state, &batch);
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: false, highlighted: vec![b], folder_list: false, layout_clean: true }
    );
    assert!(state.node_store.get_file(a).is_some(), "the file stays open");
}

#[test]
fn a_file_saved_longer_also_drops_the_layout() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _, b, list) = marked_state(dir.path());
    let path = write(dir.path(), "a.rs", "fn a() {}\nfn a2() {}\nfn a3() {}\n");
    let batch = crate::fs::watcher::WatchBatch { modified: vec![path], ..Default::default() };
    apply_fs_changes(&mut state, &batch);
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: false, highlighted: vec![b], folder_list: false, layout_clean: false }
    );
}

#[test]
fn a_new_file_in_the_folder_drops_the_folder_list_only() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, a, b, list) = marked_state(dir.path());
    let path = write(dir.path(), "c.rs", "fn c() {}\n");
    let batch = crate::fs::watcher::WatchBatch { created: vec![path], ..Default::default() };
    apply_fs_changes(&mut state, &batch);
    let mut both = vec![a, b];
    both.sort();
    assert_eq!(
        kept(&state, &list),
        Kept { git_comparison: true, highlighted: both, folder_list: false, layout_clean: true }
    );
}

// -- The order of the per-frame poll (TASK-158) ------------------------------

/// Polls until `done` holds, failing after five seconds.
fn poll_until(state: &mut AppState, what: &str, mut done: impl FnMut(&AppState) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done(state) {
        assert!(std::time::Instant::now() < deadline, "{what} never happened");
        poll_lsp(state);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Opens `a.rs` in a folder that is not a Git repository and asks for the
/// comparison, which answers Unavailable from a worker.
fn comparison_asked(dir: &Path) -> (AppState, u64) {
    let a = write(dir, "a.rs", "fn a() {}\n");
    let mut state = state_in(dir);
    let id = open_file(&mut state, &a);
    refresh_git_comparison(&mut state);
    assert!(state.git_comparison.is_loading());
    (state, id)
}

#[test]
fn a_comparison_answer_for_the_texts_it_was_asked_about_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _) = comparison_asked(dir.path());
    poll_until(&mut state, "the comparison answer", |s| !s.git_comparison.is_loading());
    assert!(matches!(state.git_comparison.status, crate::git::comparison::ComparisonStatus::Unavailable(_)));
}

#[test]
fn a_comparison_answer_for_texts_changed_since_it_was_asked_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, id) = comparison_asked(dir.path());
    // Changed in memory, without a rebuild that would invalidate the request.
    state.node_store.replace_content(id, "fn changed() {}\n".into());
    poll_until(&mut state, "the comparison answer", |s| !s.git_comparison.is_loading());
    assert_eq!(state.git_comparison.status, crate::git::comparison::ComparisonStatus::Idle);
    assert_eq!(state.git_comparison.requested_signature, None);
}

#[test]
fn a_poll_publishes_the_edges_once_when_the_indexer_and_the_comparison_both_have_news() {
    let dir = tempfile::tempdir().unwrap();
    let (mut state, _) = comparison_asked(dir.path());
    // In step with the setting, so that each flip below is news.
    state.deps.set_hold_until_ready(state.settings.lsp.wait_for_indexing);
    state.deps.take_changed();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while state.git_comparison.is_loading() {
        assert!(std::time::Instant::now() < deadline, "the comparison never answered");
        std::thread::sleep(std::time::Duration::from_millis(2));
        // The indexer has news on every poll: the setting it follows flips.
        state.settings.lsp.wait_for_indexing = !state.settings.lsp.wait_for_indexing;
        let before = state.edge_store.revision();
        poll_lsp(&mut state);
        // With one file and no links, a publication only clears the store.
        assert_eq!(state.edge_store.revision() - before, 1, "one publication per poll with news");
    }
    let before = state.edge_store.revision();
    poll_lsp(&mut state);
    assert_eq!(state.edge_store.revision(), before, "a poll without news publishes nothing");
}

#[test]
fn an_open_diff_is_asked_again_in_the_poll_where_the_git_status_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let a = write(dir.path(), "a.rs", "fn a() {}\n");
    let mut state = state_in(dir.path());
    open_file(&mut state, &a);
    open_diff(&mut state, a);
    poll_until(&mut state, "the first diff", |s| !s.diff.as_ref().unwrap().loader.is_loading());

    refresh_working_tree_changes(&mut state, 0.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        assert!(std::time::Instant::now() < deadline, "the Git status never arrived");
        std::thread::sleep(std::time::Duration::from_millis(2));
        let waiting = state.changes.is_loading();
        poll_lsp(&mut state);
        if waiting && !state.changes.is_loading() {
            break;
        }
        assert!(!state.diff.as_ref().unwrap().loader.is_loading(), "not asked again before the status arrives");
    }
    assert!(state.diff.as_ref().unwrap().loader.is_loading(), "asked again in the poll where it arrived");
}
