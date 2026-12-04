//! Image snapshots of the design, one per detail level, to compare with the
//! "Componentes Etchpad" canvas by eye and to notice a change of look.
//!
//! They render with wgpu, so they need a GPU or a software Vulkan driver
//! (lavapipe) and are ignored by default, like `perf.rs`:
//!
//! ```text
//! UPDATE_SNAPSHOTS=1 cargo test --test e2e snapshots -- --ignored   # write
//! cargo test --test e2e snapshots -- --ignored                       # compare
//! ```
//!
//! Images go to `tests/snapshots/`. The project is written to a fixed folder
//! so no random name ends up in a picture.

use std::path::PathBuf;

use egui::{Pos2, Vec2};
use egui_kittest::Harness;
use spatialcoding::app::SpatialCodingApp;
use spatialcoding::canvas::semantic::CanvasMode;

use crate::common::*;
use crate::fake_lsp;

const LIB: &str = "\
/// GlobSet represents a group of globs that can be matched together in a
/// single pass.
#[derive(Clone, Debug)]
pub struct GlobSet {
    len: usize,
    strats: Vec<Strategy>,
}

impl GlobSet {
    pub fn new() -> GlobSet {
        GlobSet { len: 0, strats: Vec::new() }
    }

    pub fn add(&mut self, index: usize) {
        self.len += index;
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

pub trait Matcher {
    fn find_at(&self, hay: &[u8]) -> Option<usize>;
}

pub enum ParseResult {
    Special(u8),
    Ok(u8),
    Err(String),
}
";

const UTIL: &str = "pub fn run(set: &GlobSet) -> bool {\n    set.is_empty()\n}\n";

/// A file whose functions call one another, as in the reference: `main →
/// run → {types, special} → print_stats`, with modules and a `use` line
/// that use nothing of it.
const MAIN: &str = "\
use std::io;

mod flags;
mod haystack;
mod logger;
mod search;

fn main() {
    if let Err(err) = run() {
        eprintln!(\"{err:#}\");
    }
}

fn run() -> io::Result<()> {
    let total = types();
    special(total);
    Ok(())
}

fn types() -> usize {
    print_stats(3);
    3
}

fn special(n: usize) {
    print_stats(n);
}

fn print_stats(n: usize) {
    println!(\"{n}\");
}
";

/// The project in a folder of a fixed name, rewritten each time.
fn project() -> PathBuf {
    let root = std::env::temp_dir().join("etchpad-snap");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), LIB).unwrap();
    std::fs::write(root.join("src/util.rs"), UTIL).unwrap();
    std::fs::write(root.join("src/main.rs"), MAIN).unwrap();
    std::fs::canonicalize(root).unwrap()
}

/// The app rendered with wgpu in a window of `size`.
fn rendered(size: Vec2) -> App {
    let mut harness = Harness::builder()
        .with_size(size)
        .with_step_dt(DEFAULT_STEP_DT)
        .wgpu()
        .build_eframe(|cc| SpatialCodingApp::new(cc));
    harness.state_mut().state_mut().lsp.manager.set_launcher(fake_lsp::launcher());
    harness.run();
    harness
}

/// The project open, `lib.rs` shown at `level`.
fn at_level(level: CanvasMode) -> App {
    showing("src/lib.rs", &["src/lib.rs", "src/util.rs"], level)
}

/// The files `open` of the project open, `shown` at the top left of the
/// canvas at `level`. The level is chosen first: Module and Code lay the
/// files out at the size of their cards.
fn showing(shown: &str, open: &[&str], level: CanvasMode) -> App {
    let root = project();
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(root.clone());
    app.run();
    let ids: Vec<u64> = open.iter().map(|path| app.open(&root.join(path))).collect();
    let id = ids[open.iter().position(|path| *path == shown).expect("the file shown is open")];
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), level, None);
    app.run();
    app.show_at(app.node_position(id), Pos2::new(420.0, 160.0));
    app.run();
    app
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn architecture() {
    at_level(CanvasMode::Architecture).snapshot("etchpad_architecture");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn package() {
    at_level(CanvasMode::Package).snapshot("etchpad_package");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn module() {
    at_level(CanvasMode::Module).snapshot("etchpad_module");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn code() {
    at_level(CanvasMode::Code).snapshot("etchpad_code");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn module_columns() {
    showing("src/main.rs", &["src/main.rs"], CanvasMode::Module).snapshot("etchpad_module_columns");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn code_columns() {
    showing("src/main.rs", &["src/main.rs"], CanvasMode::Code).snapshot("etchpad_code_columns");
}

const STORE: &str = "\
import { compose } from './compose';
import { isPlainObject } from './utils/isPlainObject';

export interface Store<S> {
  getState(): S;
  dispatch(action: Action): Action;
}

/**
 * Creates a store that holds the state tree.
 */
export function createStore<S>(reducer: Reducer<S>, preloaded?: S): Store<S> {
  let state = preloaded as S;
  const listeners: Array<() => void> = [];

  function getState(): S {
    return state;
  }

  function dispatch(action: Action): Action {
    if (!isPlainObject(action)) {
      throw new Error('Actions must be plain objects.');
    }
    state = reducer(state, action);
    listeners.forEach(listener => listener());
    return action;
  }

  return { getState, dispatch };
}

export const enhance = compose(createStore);
";

const COMPOSE: &str = "\
export function compose(...funcs: Function[]) {
  if (funcs.length === 0) {
    return <T>(arg: T) => arg;
  }
  return funcs.reduce((a, b) => (...args: any) => a(b(...args)));
}
";

const PLAIN: &str = "\
export function isPlainObject(obj: any): boolean {
  if (typeof obj !== 'object' || obj === null) return false;
  let proto = obj;
  while (Object.getPrototypeOf(proto) !== null) {
    proto = Object.getPrototypeOf(proto);
  }
  return Object.getPrototypeOf(obj) === proto;
}
";

/// A TypeScript project with a nested folder, for the Classic pictures: the
/// reference captures in `docs/codecanvas/img` are of such a project.
fn classic_project() -> PathBuf {
    let root = std::env::temp_dir().join("classic-snap");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("src/utils")).unwrap();
    std::fs::write(root.join("src/createStore.ts"), STORE).unwrap();
    std::fs::write(root.join("src/compose.ts"), COMPOSE).unwrap();
    std::fs::write(root.join("src/utils/isPlainObject.ts"), PLAIN).unwrap();
    std::fs::canonicalize(root).unwrap()
}

/// The Classic project laid out, its store file near the top left at `zoom`.
fn classic_at(zoom: f32) -> App {
    let root = classic_project();
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(root.clone());
    app.run();
    let id = app.open(&root.join("src/createStore.ts"));
    app.open(&root.join("src/compose.ts"));
    app.open(&root.join("src/utils/isPlainObject.ts"));
    app.settle_edges();
    spatialcoding::workspace::apply_layout_keeping_selection(app.app_state_mut());
    app.run();
    let viewport = &mut app.app_state_mut().viewport;
    (viewport.zoom, viewport.target_zoom) = (zoom, zoom);
    app.show_at(app.node_position(id), Pos2::new(440.0, 140.0));
    app
}

/// Classic with the code readable, as `docs/codecanvas/img/19-zoom-0.6-text.png`.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn classic_text() {
    classic_at(0.6).snapshot("classic_text");
}

/// Classic from far away, as `docs/codecanvas/img/12-zoom-0.13.png`.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn classic_overview() {
    classic_at(0.13).snapshot("classic_overview");
}

/// Classic with the pointer on a word: the row's blue band and the word's
/// rectangle, as `docs/codecanvas/img/21-lsp-hover.png`.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn classic_hover_token() {
    let mut app = classic_at(1.0);
    app.input_mut().events.push(egui::Event::PointerMoved(Pos2::new(640.0, 407.0)));
    app.run();
    app.snapshot("classic_hover_token");
}

/// Classic zoomed out with the pointer on a tinted region: its outline and
/// name, as `docs/codecanvas/img/24-lsp-zoom-0.26-labels.png`.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn classic_hover_region() {
    let mut app = classic_at(0.26);
    app.settle_syntax_trees();
    app.input_mut().events.push(egui::Event::PointerMoved(Pos2::new(500.0, 250.0)));
    app.run();
    app.snapshot("classic_hover_region");
}

/// Where a card's title `name` is painted.
fn title_at(app: &App, name: &str) -> Pos2 {
    frame_shapes(app)
        .iter()
        .find_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.job.text == name => Some(text.pos + Vec2::new(4.0, 4.0)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no card is titled {name}"))
}

/// A card selected at Module: its wire is lit, the cards that are not part
/// of it are veiled, and the legend is open.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn selection() {
    let mut app = at_level(CanvasMode::Module);
    app.settle_edges();
    let at = title_at(&app, "is_empty");
    click_at_stepping(&mut app, at, egui::Modifiers::NONE);
    app.app_state_mut().legend_open = true;
    app.run();
    app.snapshot("etchpad_selection");
}

/// Steps frames until `done` holds, while a worker thread answers.
fn wait_for(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(app) {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.step();
    }
    app.step();
    app.step();
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn search_panel() {
    use egui_kittest::kittest::Queryable as _;
    let root = project();
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(root.clone());
    app.run();
    app.open(&root.join("src/lib.rs"));
    app.get_by_label("Search").click();
    app.run();
    app.get_by_role(egui::accesskit::Role::TextInput).focus();
    app.run();
    type_text(&mut app, "GlobSet");
    wait_for(&mut app, "search results", |a| a.query_all_by_label_contains("lib.rs:").next().is_some());
    app.snapshot("etchpad_search");
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn trace_tray() {
    use egui::Key;
    let fx = fixture_named("etchpad-snap-trace");
    crate::trace_tray::write_files(&fx);
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    let mut world = crate::trace_tray::world_on(fx, app);
    crate::trace_tray::explore(&mut world.app, "src/parse.rs", "callers");
    // Taller than a third of the canvas: the picked card and its ribbons fit.
    spatialcoding::trace::actions::resize_to(world.app.app_state_mut(), 520.0).unwrap();
    crate::trace_tray::press(&mut world.app, Key::J);
    crate::trace_tray::press(&mut world.app, Key::J);
    world.app.run();
    world.app.snapshot("etchpad_trace_tray");
}

/// A trail of three steps: the two already walked are columns with their
/// cards on the hatched surface, joined by gold ribbons to the next step.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn trace_trail() {
    use egui::Key;
    let fx = fixture_named("etchpad-snap-trace-trail");
    crate::trace_tray::write_files(&fx);
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    let mut world = crate::trace_tray::world_on(fx, app);
    crate::trace_tray::explore(&mut world.app, "src/boot.rs::boot()", "dependencies");
    spatialcoding::trace::actions::resize_to(world.app.app_state_mut(), 420.0).unwrap();
    // boot → run → alpha.
    crate::trace_tray::press(&mut world.app, Key::J);
    crate::trace_tray::press(&mut world.app, Key::Enter);
    crate::trace_tray::press(&mut world.app, Key::J);
    crate::trace_tray::press(&mut world.app, Key::L);
    world.app.run();
    world.app.snapshot("etchpad_trace_trail");
}

/// The trace on the canvas: `run()` is read at Module, so its card has the
/// gold ring, the wires to what it uses are gold and the rest is veiled.
#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn trace_on_canvas() {
    use egui::Key;
    let fx = fixture_named("etchpad-snap-canvas-trace");
    crate::trace_tray::write_files(&fx);
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    let mut world = crate::trace_tray::world_on(fx, app);
    {
        let state = world.app.app_state_mut();
        state.left_panel = None;
        state.layout_dirty = false;
        for (id, at) in [(world.boot, (0.0, 40.0)), (world.entry, (0.0, 300.0)), (world.run, (820.0, 0.0)), (world.parse, (1640.0, 0.0)), (world.types, (2460.0, 60.0))] {
            state.node_store.get_file_mut(id).unwrap().position = Pos2::new(at.0, at.1);
        }
        state.settings.canvas_mode = CanvasMode::Module;
        state.viewport.zoom = 0.42;
        state.viewport.target_zoom = 0.42;
    }
    world.app.show_at(Pos2::new(1500.0, 260.0), Pos2::new(700.0, 240.0));
    crate::trace_tray::explore(&mut world.app, "src/run.rs::run()", "dependencies");
    crate::trace_tray::press(&mut world.app, Key::J);
    world.app.snapshot("etchpad_trace_canvas");
}

/// A repository whose commits have the same hashes on every run: fixed
/// author, dates and content.
fn git_project() -> Fixture {
    use std::process::Command;
    let fx = fixture_named("etchpad-snap-git");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&fx.root)
            .args(["-c", "user.name=Etchpad", "-c", "user.email=etchpad@example.com"])
            .args(args)
            .env("GIT_AUTHOR_DATE", "2026-01-01T12:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T12:00:00Z")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    git(&["init", "-q", "-b", "trunk"]);
    git(&["add", "Cargo.toml", "README.md", "src", "web"]);
    git(&["commit", "-qm", "init"]);
    std::fs::write(fx.path("src/main.rs"), "mod util;\n\nfn main() {\n    util::hello();\n    second();\n}\n").unwrap();
    git(&["commit", "-qam", "edit main"]);
    std::fs::write(fx.path("src/util.rs"), "pub fn hello() {}\npub fn extra() {}\n").unwrap();
    git(&["commit", "-qam", "edit util"]);
    // An edit that is not committed, for the local changes.
    std::fs::write(fx.path("web/a.ts"), "export const a = 2;\n").unwrap();
    fx
}

#[test]
#[ignore = "renders with wgpu: needs a GPU or a software Vulkan driver"]
fn changes_panel() {
    use egui_kittest::kittest::Queryable as _;
    let fx = git_project();
    let mut app = rendered(Vec2::new(1400.0, 900.0));
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    wait_for(&mut app, "git status", |a| a.app_state().changes.is_known());
    app.get_by_label("Changes").click();
    app.run();
    wait_for(&mut app, "the changes", |a| a.query_by_label("web/a.ts").is_some());
    app.snapshot("etchpad_changes_local");
    app.get_by_label("Commits").click();
    wait_for(&mut app, "the history", |a| a.query_by_label_contains("edit util").is_some());
    app.snapshot("etchpad_changes_commits");
}
