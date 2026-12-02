//! The trace tray: callers and dependencies of a construct, the trail, the
//! call sites and the relative focus, on a project made to the measures of
//! the Etchpad replay D7 (a file with six functions that a few others use).

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use serde_json::json;
use spatialcoding::analysis::dependencies::LineSpan;
use spatialcoding::edges::edge_store::{EdgeKind, NameSpan};
use spatialcoding::trace::{Direction, TrayMode};

use crate::common::*;

/// Six functions, the last of which takes `HiArgs` twice.
const PARSE: &str = "pub fn alpha() {}\npub fn beta() {}\npub fn gamma() {}\npub fn delta() {}\npub fn eps() {}\npub fn zeta(a: HiArgs) -> HiArgs {}\n";
/// Uses four of them, one per line.
const RUN: &str = "use crate::parse;\n\npub fn run() {\n    parse::alpha();\n    parse::beta();\n    parse::gamma();\n    parse::delta();\n}\n";
const ENTRY: &str = "fn main() {\n    parse::alpha();\n}\n";
const TYPES: &str = "pub struct HiArgs {}\n";
const BOOT: &str = "fn boot() {\n    run::run();\n}\n";

pub struct World {
    pub app: App,
    pub _fx: Fixture,
    pub parse: u64,
    pub run: u64,
    pub entry: u64,
    pub types: u64,
    pub boot: u64,
}

/// `from` uses what is on `to_line` of `to`, at `line`, `col` bytes in.
fn uses(app: &mut App, from: u64, line: usize, col: usize, to: u64, to_line: usize) {
    app.app_state_mut().edge_store.add_full(
        from,
        to,
        Some("function".into()),
        Some("function".into()),
        Some(LineSpan { start: line, end: line }),
        Some(LineSpan { start: to_line, end: to_line }),
        Some(NameSpan { line: to_line, start_byte: 7, end_byte: 12 }),
        Some(NameSpan { line, start_byte: col, end_byte: col + 4 }),
        EdgeKind::Direct,
    );
}

pub fn world() -> World {
    world_in(fixture())
}

/// Writes the files of the project; do it before the app loads the folder.
pub fn write_files(fx: &Fixture) {
    for (path, text) in [("src/parse.rs", PARSE), ("src/run.rs", RUN), ("src/entry.rs", ENTRY), ("src/types.rs", TYPES), ("src/boot.rs", BOOT)] {
        std::fs::write(fx.path(path), text).unwrap();
    }
}

pub fn world_in(fx: Fixture) -> World {
    write_files(&fx);
    let app = app_with(&fx);
    world_on(fx, app)
}

/// The same project in `fx`, on an `app` that has loaded it.
pub fn world_on(fx: Fixture, mut app: App) -> World {
    let parse = app.open(&fx.path("src/parse.rs"));
    let run = app.open(&fx.path("src/run.rs"));
    let entry = app.open(&fx.path("src/entry.rs"));
    let types = app.open(&fx.path("src/types.rs"));
    let boot = app.open(&fx.path("src/boot.rs"));
    app.app_state_mut().edge_store.clear();
    for (n, to_line) in [0, 1, 2, 3].into_iter().enumerate() {
        uses(&mut app, run, 3 + n, 11, parse, to_line);
    }
    uses(&mut app, entry, 1, 11, parse, 0);
    uses(&mut app, parse, 5, 15, types, 0);
    uses(&mut app, parse, 5, 27, types, 0);
    uses(&mut app, boot, 1, 9, run, 2);
    app.run();
    World { app, _fx: fx, parse, run, entry, types, boot }
}

pub fn explore(app: &mut App, key: &str, direction: &str) {
    spatialcoding::commands::run(app.app_state_mut(), "trace:explore", &json!({ "key": key, "direction": direction })).unwrap();
    for _ in 0..3 {
        app.step();
    }
}

pub fn press(app: &mut App, key: Key) {
    app.press_key(key);
    for _ in 0..2 {
        app.step();
    }
}

fn shown(app: &App, label: &str) -> bool {
    app.query_by_label(label).is_some()
}

fn trace(app: &App) -> &spatialcoding::trace::TraceState {
    app.app_state().trace.as_ref().expect("the tray is open")
}

#[test]
fn callers_narrow_the_members_and_count_the_call_sites() {
    let mut w = world();
    let canvas_before = w.app.app_state().canvas_rect.height();
    explore(&mut w.app, "src/parse.rs", "callers");

    // Both columns are counted from the start; the callers are listed.
    assert!(shown(&w.app, "Callers \u{b7} 2") && shown(&w.app, "Dependencies \u{b7} 1"));
    assert!(shown(&w.app, "5 calls from 2 callers"), "places and constructs are different counts");
    assert!(shown(&w.app, "Showing 4 of 6 members: the ones with callers"));
    assert!(shown(&w.app, "run \u{b7} 4 calls") && shown(&w.app, "main \u{b7} 1 call"));
    assert!(!shown(&w.app, "No call sites"), "nothing is picked yet");
    assert!(w.app.app_state().canvas_rect.height() < canvas_before, "the tray takes room from the canvas");

    // main: one of the six members, one place.
    press(&mut w.app, Key::J);
    assert!(shown(&w.app, "Showing 1 of 6 members: those main touches"));
    assert!(shown(&w.app, "Call site 1/1"));

    // run: four of the six, four places, walked with `.` and `,`.
    press(&mut w.app, Key::J);
    assert!(shown(&w.app, "Showing 4 of 6 members: those run touches"));
    assert!(shown(&w.app, "Call site 1/4"));
    let level = w.app.app_state().canvas_mode();
    let zoom = w.app.app_state().viewport.zoom;
    press(&mut w.app, Key::Period);
    assert!(shown(&w.app, "Call site 2/4"));
    let target = w.app.app_state().lsp.target.expect("the line is marked");
    assert_eq!((target.node_id, target.start_line), (w.run, 4), "the second place is on line 4 of run.rs");
    press(&mut w.app, Key::Comma);
    press(&mut w.app, Key::Comma);
    assert!(shown(&w.app, "Call site 4/4"), "round the start");
    assert_eq!((w.app.app_state().canvas_mode(), w.app.app_state().viewport.zoom), (level, zoom), "looking around changes neither level nor zoom");

    // Esc lets go of the focus first, then closes the tray.
    press(&mut w.app, Key::Escape);
    assert!(trace(&w.app).frame().focus.is_none());
    assert!(shown(&w.app, "Showing 4 of 6 members: the ones with callers"), "all the connected members are back");
    press(&mut w.app, Key::Escape);
    assert!(w.app.app_state().trace.is_none());
    assert!((w.app.app_state().canvas_rect.height() - canvas_before).abs() < 1.0, "the canvas has its room back");
}

#[test]
fn dependencies_narrow_to_the_member_that_uses_them() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    press(&mut w.app, Key::L);
    assert_eq!(trace(&w.app).direction(), Direction::Dependencies);
    assert!(shown(&w.app, "2 calls to 1 dependency"));
    assert!(shown(&w.app, "HiArgs \u{b7} 2 calls"));
    press(&mut w.app, Key::J);
    assert!(shown(&w.app, "Showing 1 of 6 members: those HiArgs touches"));
    assert!(shown(&w.app, "Call site 1/2"));
    // The call sites of a dependency are in the traced file itself.
    press(&mut w.app, Key::Period);
    let target = w.app.app_state().lsp.target.unwrap();
    assert_eq!((target.node_id, target.start_line), (w.parse, 5));
}

#[test]
fn following_rows_builds_a_trail_that_goes_back_and_keeps_the_history() {
    let mut w = world();
    explore(&mut w.app, "src/boot.rs::boot()", "dependencies");
    assert!(shown(&w.app, "run \u{b7} 1 call"));
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::Enter);
    assert_eq!(trace(&w.app).primary().as_str(), "src/run.rs::run()");
    assert!(shown(&w.app, "alpha \u{b7} 1 call"), "run() uses four of the functions");
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::L);
    assert_eq!(trace(&w.app).frame().trail.len(), 3, "boot, run, alpha");
    assert_eq!(trace(&w.app).primary().as_str(), "src/parse.rs::alpha()");
    assert!(shown(&w.app, "Step 1: boot") && shown(&w.app, "Step 2: run"));
    // Seen from alpha, the step before it is a caller of it, with its place.
    assert!(shown(&w.app, "Call site 1/1"), "the link between run and alpha");

    // Shift+H reads the step before; the trail stays.
    w.app.press_key_modifiers(Modifiers::SHIFT, Key::H);
    w.app.step();
    assert_eq!(trace(&w.app).primary().as_str(), "src/run.rs::run()");
    assert_eq!(trace(&w.app).frame().trail.len(), 3);
    w.app.press_key_modifiers(Modifiers::SHIFT, Key::L);
    w.app.step();
    assert_eq!(trace(&w.app).primary().as_str(), "src/parse.rs::alpha()");

    // The history is separate from the trail.
    let (at, of) = trace(&w.app).position();
    w.app.press_key_modifiers(Modifiers::ALT, Key::ArrowLeft);
    w.app.step();
    assert_eq!(trace(&w.app).position(), (at - 1, of));
    assert!(shown(&w.app, &format!("History {}/{of}", at - 1)));
    // The first step is clickable.
    w.app.get_by_label("Step 1: boot").click();
    w.app.step();
    assert_eq!(trace(&w.app).primary().as_str(), "src/boot.rs::boot()");
}

#[test]
fn widening_reads_the_container_and_the_history_goes_back() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs::alpha()", "callers");
    assert!(shown(&w.app, "Exploring alpha"));
    w.app.get_by_label("Widen to parse.rs").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert_eq!(trace(&w.app).primary().as_str(), "src/parse.rs");
    assert!(shown(&w.app, "Exploring parse.rs"));
    w.app.press_key_modifiers(Modifiers::ALT, Key::ArrowLeft);
    w.app.step();
    assert_eq!(trace(&w.app).primary().as_str(), "src/parse.rs::alpha()");
}

#[test]
fn a_construct_with_no_relation_says_so_and_never_shows_a_bare_zero() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs::eps()", "callers");
    assert!(shown(&w.app, "No callers in the 5 open files and 6 closed ones"), "the rest of the folder was read too");
    assert!(shown(&w.app, "Callers \u{b7} 0"), "settled, so zero is true");

    // While the indexer waits, an empty column is a column still loading.
    let fx = fixture();
    let mut app = app_with(&fx);
    spatialcoding::workspace::open_file(app.app_state_mut(), &fx.path("src/main.rs"));
    spatialcoding::commands::run(app.app_state_mut(), "trace:explore", &json!({ "key": "src/main.rs::main()" })).unwrap();
    app.step();
    assert!(app.app_state().deps.is_waiting(), "the servers have not answered yet");
    assert!(shown(&app, "Loading\u{2026}"), "waiting for the servers");
    assert!(app.query_by_label("No callers in the 1 open file and 5 closed ones").is_none());
    assert!(!shown(&app, "Callers \u{b7} 0"), "an empty column that is still loading is not zero");
    assert!(shown(&app, "Callers \u{b7} \u{2026}"));
    // Once they answered, the same column says what it found.
    app.settle_edges();
    assert!(!shown(&app, "Loading\u{2026}"));
}

#[test]
fn the_keys_do_nothing_while_the_tray_is_closed() {
    let mut w = world();
    w.app.app_state_mut().selection.select(w.parse);
    for key in [Key::H, Key::J, Key::K, Key::L, Key::Enter, Key::Period, Key::Comma] {
        press(&mut w.app, key);
    }
    w.app.press_key_modifiers(Modifiers::SHIFT, Key::H);
    w.app.step();
    assert!(w.app.app_state().trace.is_none());
    assert_eq!(w.app.selected(), [w.parse], "nothing else reacted");
}

#[test]
fn the_tray_maximizes_minimizes_and_closes_without_moving_the_canvas() {
    let mut w = world();
    let canvas = w.app.app_state().canvas_rect;
    let zoom = w.app.app_state().viewport.zoom;
    let offset = w.app.app_state().viewport.offset;
    explore(&mut w.app, "src/parse.rs", "callers");
    let docked = w.app.app_state().canvas_rect.height();
    assert!(docked < canvas.height());

    w.app.get_by_label("Maximize the trace tray").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert_eq!(trace(&w.app).tray, TrayMode::Maximized);
    assert!(w.app.app_state().canvas_rect.height() < docked, "a maximized tray leaves less of the canvas");
    w.app.get_by_label("Restore the trace tray").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert_eq!(trace(&w.app).tray, TrayMode::Docked);

    w.app.get_by_label("Minimize the trace tray").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert_eq!(trace(&w.app).tray, TrayMode::Minimized);
    assert!(w.app.app_state().canvas_rect.height() > docked, "only the header is left");
    assert!(w.app.query_by_label("Callers \u{b7} 2").is_none(), "the columns are folded away");
    w.app.get_by_label("Open the trace tray").click();
    for _ in 0..3 {
        w.app.step();
    }

    w.app.get_by_label("Close the trace tray").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert!(w.app.app_state().trace.is_none());
    assert!((w.app.app_state().canvas_rect.height() - canvas.height()).abs() < 1.0);
    assert_eq!((w.app.app_state().viewport.zoom, w.app.app_state().viewport.offset), (zoom, offset), "closing does not move the camera");
}

#[test]
fn go_to_pans_to_the_construct_and_the_commands_answer_with_the_state() {
    let mut w = world();
    w.app.app_state_mut().settings.lsp.smooth_transition = false;
    explore(&mut w.app, "src/run.rs::run()", "dependencies");
    let level = w.app.app_state().canvas_mode();
    let zoom = w.app.app_state().viewport.zoom;
    w.app.get_by_label("go to run on the canvas").click();
    for _ in 0..3 {
        w.app.step();
    }
    assert_eq!(w.app.selected(), [w.run]);
    assert_eq!((w.app.app_state().canvas_mode(), w.app.app_state().viewport.zoom), (level, zoom));

    let answer = spatialcoding::commands::run(w.app.app_state_mut(), "trace:nextRow", &json!({})).unwrap();
    assert_eq!(answer["primary"], "src/run.rs::run()");
    assert_eq!(answer["direction"], "Dependencies");
    assert_eq!(answer["focus"], "src/parse.rs::alpha()");
    assert_eq!(answer["call_site"]["count"], 1);
    assert_eq!(answer["loading"], false);
    let _ = (w.entry, w.types, w.boot);
}

#[test]
fn the_focused_card_shows_its_code_with_the_call_site_marked() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::J);
    let shapes = frame_shapes(&w.app);
    assert!(texts_equal(&shapes, "    parse::alpha();") >= 1, "the caller's code is in its card");
    assert!(texts_equal(&shapes, "pub fn alpha() {}") >= 1, "and the traced file's members in theirs");
    // The marked row is in the tray's own color, not the amber of the canvas.
    let mark = spatialcoding::ui::tokens::with_alpha(spatialcoding::ui::tokens::tokens().relative, 70);
    let marked = shapes.iter().filter(|shape| matches!(shape, egui::Shape::Rect(r) if r.fill == mark)).count();
    assert_eq!(marked, 1, "one row is marked: the place in main()'s card");
    let amber = w.app.app_state().theme.accent.gamma_multiply(0.28);
    assert!(!shapes.iter().any(|shape| matches!(shape, egui::Shape::Rect(r) if r.fill == amber)));
    // The members the focus does not touch are out of the column.
    assert!(!shown(&w.app, "Card eps"));
    assert!(shown(&w.app, "Card alpha") && shown(&w.app, "Card run"));
}

/// The ribbons are meshes in the tray's tint; nothing else in the tray is.
/// The one of the current call site is strong, the others faint.
fn ribbons_of(app: &App, alpha: u8) -> usize {
    use spatialcoding::ui::tokens::{tokens, with_alpha};
    let tint = with_alpha(tokens().relative, alpha);
    frame_shapes(app)
        .iter()
        .filter(|shape| matches!(shape, egui::Shape::Mesh(mesh) if mesh.vertices.iter().all(|v| v.color == tint)))
        .count()
}

fn ribbons(app: &App) -> usize {
    ribbons_of(app, spatialcoding::ui::trace_tray::CURRENT_ALPHA)
}

#[test]
fn every_call_site_has_a_ribbon_and_the_current_one_is_the_strong_one() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::J);
    let other = spatialcoding::ui::trace_tray::OTHER_ALPHA;
    let focus = |app: &App| trace(app).frame().focus.as_ref().map(|key| key.as_str().to_owned());
    // run() calls four of the functions: the current place, and three more.
    assert_eq!(focus(&w.app).as_deref(), Some("src/run.rs::run()"));
    assert_eq!((ribbons(&w.app), ribbons_of(&w.app, other)), (1, 3));
    // main() calls one: one ribbon.
    press(&mut w.app, Key::K);
    assert_eq!(focus(&w.app).as_deref(), Some("src/entry.rs::main()"));
    assert_eq!((ribbons(&w.app), ribbons_of(&w.app, other)), (1, 0));
}

#[test]
fn the_cards_of_the_tray_are_the_cards_of_the_canvas() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::J);
    let shapes = frame_shapes(&w.app);
    // The fill of a function's card and the title of the canvas's cards.
    let method = spatialcoding::canvas::scope_palette::scope_palette(spatialcoding::model::Hue::Method);
    assert!(shapes.iter().any(|shape| matches!(shape, egui::Shape::Rect(r) if r.fill == method.bg)), "a card in the color of its kind");
    assert!(texts_equal(&shapes, "function") >= 1 && texts_equal(&shapes, "PUBLIC") >= 1, "kind and visibility in the title");
    // A card folds on its own: its code, then its signature, then its title.
    assert!(texts_equal(&shapes, "pub fn alpha() {}") >= 1);
    w.app.get_by_label("Fold card alpha").click();
    w.app.run();
    w.app.get_by_label("Fold card alpha").click();
    w.app.run();
    let shapes = frame_shapes(&w.app);
    assert_eq!(texts_equal(&shapes, "pub fn alpha() {}"), 0, "only the title is left");
    assert!(shown(&w.app, "Card alpha"));
}

#[test]
fn the_options_are_in_the_header_when_it_is_wide_and_the_tree_of_callers_folds() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    // 1400 px wide: the options are in the header, not in a menu.
    assert!(w.app.query_by_label("Options").is_none());
    assert_eq!(trace(&w.app).options.members, spatialcoding::trace::Members::Connected);
    w.app.get_by_label("Members: All").click();
    w.app.run();
    assert_eq!(trace(&w.app).options.members, spatialcoding::trace::Members::All);
    w.app.get_by_label("Signatures: On").click();
    w.app.run();
    assert_eq!(trace(&w.app).options.signatures, spatialcoding::trace::Signatures::On);
    // The callers are a tree: folding the file hides its constructs.
    assert!(shown(&w.app, "run \u{b7} 4 calls"));
    w.app.get_by_label("Fold run.rs").click();
    w.app.run();
    assert!(!shown(&w.app, "run \u{b7} 4 calls"));
    assert!(shown(&w.app, "main \u{b7} 1 call"), "the other file's are still there");
    w.app.get_by_label("Unfold run.rs").click();
    w.app.run();
    assert!(shown(&w.app, "run \u{b7} 4 calls"));
}

#[test]
fn a_narrow_tray_keeps_its_options_in_a_menu() {
    let fx = fixture();
    write_files(&fx);
    let mut app = app_sized(egui::Vec2::new(900.0, 700.0), DEFAULT_STEP_DT);
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    let mut w = world_on(fx, app);
    explore(&mut w.app, "src/parse.rs", "callers");
    assert!(w.app.query_by_label("Members: All").is_none(), "no room for the options in the header");
    w.app.get_by_label("Options").click();
    w.app.run();
    w.app.get_by_label("All").click();
    w.app.run();
    assert_eq!(trace(&w.app).options.members, spatialcoding::trace::Members::All);
}

#[test]
fn the_open_tray_marks_the_trace_on_the_canvas() {
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::trace::actions::on_canvas;

    let mut w = world();
    w.app.app_state_mut().settings.canvas_mode = CanvasMode::Module;
    w.app.run();
    assert!(on_canvas(w.app.app_state()).is_none(), "nothing with the tray closed");
    let gold = spatialcoding::ui::tokens::tokens().trace_gold;
    let golden = |app: &App| {
        frame_shapes(app)
            .iter()
            .filter(|shape| match shape {
                egui::Shape::CubicBezier(curve) => matches!(curve.stroke.color, egui::epaint::ColorMode::Solid(color) if color == gold),
                egui::Shape::Rect(rect) => rect.stroke.color == gold,
                _ => false,
            })
            .count()
    };
    assert_eq!(golden(&w.app), 0);
    explore(&mut w.app, "src/run.rs::run()", "dependencies");
    let marks = on_canvas(w.app.app_state()).unwrap();
    assert_eq!(marks.primary.map(|mark| (mark.node, mark.decl_line)), Some((w.run, 2)));
    // run() uses four functions of parse.rs: four ends, and the wires to them.
    assert_eq!(marks.connected.len(), 4);
    assert!(marks.connected.iter().all(|mark| mark.node == w.parse));
    assert_eq!(marks.wires().len(), 4);
    assert!(marks.wires().iter().all(|(from, to)| from.node == w.run && to.node == w.parse));
    assert_eq!(marks.lines_of(w.parse), [0, 1, 2, 3].into_iter().collect());
    assert!(marks.lines_of(w.types).is_empty(), "a file the trace does not reach");
    assert!(golden(&w.app) >= 1, "the traced card's ring or its wires are gold");
    // The focused dependency and the place it is used at.
    press(&mut w.app, Key::J);
    let marks = on_canvas(w.app.app_state()).unwrap();
    assert_eq!(marks.focus.map(|mark| (mark.node, mark.decl_line)), Some((w.parse, 0)));
    assert_eq!(marks.site, Some((w.run, 3)), "the call of alpha() in run()");
    // Callers read the other way: the wires end on the traced construct.
    explore(&mut w.app, "src/run.rs::run()", "callers");
    let marks = on_canvas(w.app.app_state()).unwrap();
    assert!(marks.wires().iter().all(|(from, to)| from.node == w.boot && to.node == w.run), "{:?}", marks.wires());
    press(&mut w.app, Key::Escape);
    press(&mut w.app, Key::Escape);
    assert!(on_canvas(w.app.app_state()).is_none());
    assert_eq!(golden(&w.app), 0, "closing the tray clears the canvas");
}

#[test]
fn the_call_site_is_joined_to_the_traced_card_by_a_ribbon() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    assert_eq!(ribbons(&w.app), 0, "no caller is read yet, so no call site is marked");
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::J);
    assert_eq!(ribbons(&w.app), 1, "the marked line of main()'s card runs to the traced card");
    // Closing the tray takes it away with the cards.
    press(&mut w.app, Key::Escape);
    press(&mut w.app, Key::Escape);
    let _ = (w.entry, w.types, w.boot);
}

/// Only `util.rs` is open: `main.rs`, which calls `hello`, is not.
fn only_util() -> (App, Fixture, u64) {
    let fx = fixture();
    let mut app = app_with(&fx);
    let util = app.open(&fx.path("src/util.rs"));
    (app, fx, util)
}

fn describe(app: &mut App) -> serde_json::Value {
    spatialcoding::trace::actions::describe(app.app_state())
}

#[test]
fn a_caller_in_a_closed_file_is_listed_read_and_followed_without_opening_it() {
    let (mut app, _fx, util) = only_util();
    explore(&mut app, "src/util.rs::hello()", "callers");
    app.settle_edges();
    let state = describe(&mut app);
    assert_eq!(state["rows"], json!(["src/main.rs::main()"]), "the caller is in a file that is not open");
    assert_eq!(state["closed_rows"], json!(["src/main.rs::main()"]));
    assert_eq!((state["files"].as_u64(), state["loading"].as_bool()), (Some(1), Some(false)));
    assert!(shown(&app, "in the 1 open file and 5 closed ones"));
    assert!(shown(&app, "closed"), "the row says its file is closed");

    // Picked, it shows its code and the place of the call, from disk.
    press(&mut app, Key::J);
    let state = describe(&mut app);
    assert_eq!(state["focus"], json!("src/main.rs::main()"));
    assert_eq!(state["call_site"], json!({ "index": 1, "count": 1 }));
    assert!(shown(&app, "Open main on the canvas"));
    // Going through the call sites opens nothing and leaves the canvas alone.
    let before = (app.app_state().viewport.offset, app.app_state().node_store.file_nodes.len());
    spatialcoding::commands::run(app.app_state_mut(), "trace:nextCallSite", &json!({})).unwrap();
    app.run();
    assert_eq!((app.app_state().viewport.offset, app.app_state().node_store.file_nodes.len()), before);

    // Followed, the closed construct is the one being read: what it uses is
    // the open file it came from.
    press(&mut app, Key::Enter);
    app.settle_edges();
    let state = describe(&mut app);
    assert_eq!(state["primary"], json!("src/main.rs::main()"));
    assert!(shown(&app, "Exploring main"));
    spatialcoding::commands::run(app.app_state_mut(), "trace:dependencies", &json!({})).unwrap();
    app.settle_edges();
    let state = describe(&mut app);
    assert_eq!(state["rows"], json!(["src/util.rs::hello()"]));
    assert_eq!(state["closed_rows"], json!([]));
    assert_eq!(app.app_state().node_store.file_nodes.len(), 1, "reading a closed file does not open it");
    assert!(app.app_state().node_store.get_file(util).is_some());
}

#[test]
fn opening_a_closed_construct_on_the_canvas_opens_its_file_and_goes_there() {
    let (mut app, fx, _util) = only_util();
    explore(&mut app, "src/util.rs::hello()", "callers");
    app.settle_edges();
    press(&mut app, Key::J);
    spatialcoding::commands::run(app.app_state_mut(), "trace:openOnCanvas", &json!({})).unwrap();
    app.settle_edges();
    let main = app.app_state().node_store.file_nodes.values().find(|node| node.path == fx.path("src/main.rs")).map(|node| node.id);
    assert!(main.is_some(), "main.rs is on the canvas now");
    assert_eq!(app.selected(), vec![main.unwrap()]);
    let state = describe(&mut app);
    assert_eq!(state["rows"], json!(["src/main.rs::main()"]), "the same caller, from the edges now");
    assert_eq!(state["closed_rows"], json!([]));
    assert_eq!(state["call_site"]["count"], json!(1), "not counted twice");
}

#[test]
fn the_canvas_reads_the_same_edges_and_relations_with_the_closed_files_read() {
    let mut w = world();
    let before = (w.app.app_state().edge_store.len(), w.app.app_state().edge_store.revision());
    explore(&mut w.app, "src/parse.rs", "callers");
    w.app.settle_edges();
    let relations = w.app.app_state().relations.len();
    assert!(w.app.app_state().reach.reading().is_some(), "the folder was read");
    assert_eq!((w.app.app_state().edge_store.len(), w.app.app_state().edge_store.revision()), before, "reading past the open files adds no edge");
    spatialcoding::commands::run(w.app.app_state_mut(), "trace:close", &json!({})).unwrap();
    w.app.run();
    assert!(w.app.app_state().reach.reading().is_none(), "nothing is kept with the tray closed");
    assert_eq!(w.app.app_state().relations.len(), relations);

    // A closed caller has no mark on the canvas: only what is open has.
    let (mut app, _fx, _util) = only_util();
    explore(&mut app, "src/util.rs::hello()", "callers");
    app.settle_edges();
    let on_canvas = spatialcoding::trace::actions::on_canvas(app.app_state()).unwrap();
    assert!(on_canvas.primary.is_some());
    assert!(on_canvas.connected.is_empty() && on_canvas.site.is_none());
}

#[test]
fn with_no_language_server_the_closed_files_show_their_imports_and_the_tray_says_so() {
    let fx = fixture();
    let mut app = app_with(&fx);
    app.app_state_mut().lsp.manager.set_launcher(std::sync::Arc::new(|_, _| Err("no server here".to_owned())));
    app.open(&fx.path("web/a.ts"));
    explore(&mut app, "web/a.ts", "callers");
    app.settle_edges();
    let state = describe(&mut app);
    assert_eq!(state["rows"], json!(["web/app.ts"]), "the import was read from the syntax of the closed file");
    assert_eq!(state["closed_rows"], json!(["web/app.ts"]));
    assert!(shown(&app, "Closed files: imports only. No language server answers for .ts"));
}

#[test]
fn the_column_is_loading_while_the_closed_files_are_being_read() {
    let (mut app, _fx, _util) = only_util();
    app.app_state_mut().reach.inline = false;
    spatialcoding::commands::run(app.app_state_mut(), "trace:explore", &json!({ "key": "src/util.rs::hello()" })).unwrap();
    app.step();
    assert!(app.app_state().reach.is_loading(), "the folder is read away from the frame");
    assert!(shown(&app, "Loading\u{2026}"));
    assert!(!shown(&app, "Callers \u{b7} 0"), "not zero while the closed files are unread");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.app_state().reach.is_loading() || app.app_state().deps.is_waiting() {
        assert!(std::time::Instant::now() < deadline, "timed out reading the closed files");
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.step();
    }
    app.run();
    assert_eq!(describe(&mut app)["rows"], json!(["src/main.rs::main()"]));
    assert!(!shown(&app, "Loading\u{2026}"));
}

/// How many boxes and beams the frame has in the stroke of `look`.
fn callouts(app: &App, look: spatialcoding::ui::tokens::Callout) -> (usize, usize) {
    let stroke = look.colors().1;
    let shapes = frame_shapes(app);
    let boxes = shapes.iter().filter(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.stroke.color == stroke)).count();
    let beams = shapes.iter().filter(|shape| matches!(shape, egui::Shape::LineSegment { stroke: line, .. } if line.color == stroke)).count();
    (boxes, beams)
}

#[test]
fn the_call_site_has_a_callout_over_its_name_with_a_beam_and_the_others_a_faint_one() {
    use spatialcoding::trace::actions::on_canvas;
    use spatialcoding::ui::tokens::Callout;

    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    // Other things of the tray are drawn in these strokes too: count from here.
    let (no_boxes, no_beams) = callouts(&w.app, Callout::Relative);
    assert_eq!(no_boxes, 0, "no call site is read yet");
    assert_eq!(on_canvas(w.app.app_state()).unwrap().site_name, None);
    press(&mut w.app, Key::J);
    press(&mut w.app, Key::J);
    // run() is picked: its four calls are in its card, the first is current.
    let (boxes, beams) = callouts(&w.app, Callout::Relative);
    assert!(boxes >= 1 && beams > no_beams, "a box over the name and a beam to the ribbon: {boxes} boxes, {beams} beams");
    assert_eq!(callouts(&w.app, Callout::Member).0, 3, "the other three call sites");
    assert_eq!(callouts(&w.app, Callout::Focus).0, 0);
    let marks = on_canvas(w.app.app_state()).unwrap();
    assert_eq!((marks.site, marks.site_name, marks.relative), (Some((w.run, 3)), Some((11, 15)), true), "the canvas boxes the same name");

    // The next call site moves the callout with it.
    press(&mut w.app, Key::Period);
    assert_eq!(on_canvas(w.app.app_state()).unwrap().site, Some((w.run, 4)));
    assert_eq!(callouts(&w.app, Callout::Member).0, 3);

    // Followed, run() is read from the step before: the callout is the trail's.
    press(&mut w.app, Key::Enter);
    let marks = on_canvas(w.app.app_state()).unwrap();
    assert!(!marks.relative && marks.site_name.is_some());
    assert!(callouts(&w.app, Callout::Focus).0 >= 1);
    assert_eq!(callouts(&w.app, Callout::Relative).0, 0);
}

#[test]
fn space_gives_the_keys_to_the_canvas_and_shift_space_takes_them_back() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    assert_eq!(describe(&mut w.app)["keys"], json!("tray"));
    press(&mut w.app, Key::Space);
    assert_eq!(describe(&mut w.app)["keys"], json!("canvas"));
    assert!(shown(&w.app, "Keys: canvas"));
    press(&mut w.app, Key::J);
    assert_eq!(describe(&mut w.app)["focus"], json!(null), "j is not the tray's now");
    w.app.press_key_modifiers(Modifiers::SHIFT, Key::Space);
    w.app.step();
    w.app.step();
    assert_eq!(describe(&mut w.app)["keys"], json!("tray"));
    assert!(!shown(&w.app, "Keys: canvas"));
    press(&mut w.app, Key::J);
    assert!(describe(&mut w.app)["focus"].is_string());
}

#[test]
fn the_bar_resizes_the_tray_and_the_columns_are_dragged_wider() {
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    let height = |app: &App| trace(app).height;
    let start = height(&w.app);
    spatialcoding::commands::run(w.app.app_state_mut(), "trace:taller", &json!({})).unwrap();
    w.app.run();
    assert_eq!(height(&w.app), start + 40.0);
    // With the bar focused the arrows do the same.
    w.app.get_by_label("Trace tray bar").click();
    w.app.run();
    press(&mut w.app, Key::ArrowDown);
    w.app.run();
    assert_eq!(height(&w.app), start);
    press(&mut w.app, Key::ArrowUp);
    w.app.run();
    assert_eq!(height(&w.app), start + 40.0);

    // The edge of a column is dragged to make the columns wider.
    assert_eq!(trace(&w.app).column_width, 340.0);
    let edge = center_of(&w.app.query_all_by_label("Resize the trace columns").next().unwrap());
    drag(&mut w.app, edge, edge + egui::vec2(60.0, 0.0));
    let wide = trace(&w.app).column_width;
    assert!((wide - 400.0).abs() <= 2.0, "60 points wider: {wide}");
    let edge = center_of(&w.app.query_all_by_label("Resize the trace columns").next().unwrap());
    drag(&mut w.app, edge, edge - egui::vec2(900.0, 0.0));
    assert_eq!(trace(&w.app).column_width, 240.0, "never narrower than its least");
}

#[test]
fn a_double_click_on_the_bar_fits_the_tray_to_its_content() {
    // Frames of 1/60 s: both clicks of a double click are close enough.
    let fx = fixture();
    write_files(&fx);
    let app = app_with_stepping(&fx, 1.0 / 60.0);
    let mut w = world_on(fx, app);
    explore(&mut w.app, "src/parse.rs", "callers");
    for _ in 0..30 {
        w.app.step();
    }
    let start = trace(&w.app).height;
    let bar = center_of(&w.app.get_by_label("Trace tray bar"));
    double_click_at(&mut w.app, bar);
    let fitted = trace(&w.app).height;
    assert_ne!(fitted, start, "the tray took the height of what it shows");
    // What it shows is the same, so fitting again changes nothing.
    double_click_at(&mut w.app, bar);
    assert_eq!(trace(&w.app).height, fitted);
}

#[test]
fn a_dependency_no_import_names_is_found_by_asking_where_the_names_are_defined() {
    let fx = fixture();
    // solo() calls hello() of util.rs with no `mod` and no `use`.
    std::fs::write(fx.path("src/solo.rs"), "fn solo() {\n    hello();\n}\n").unwrap();
    let mut app = app_with(&fx);
    app.open(&fx.path("src/solo.rs"));
    explore(&mut app, "src/solo.rs::solo()", "dependencies");
    app.settle_edges();
    let state = describe(&mut app);
    assert_eq!(state["rows"], json!(["src/util.rs::hello()"]), "the language server said where hello is defined");
    assert_eq!(state["closed_rows"], json!(["src/util.rs::hello()"]));
    assert_eq!(state["loading"], json!(false));
    assert_eq!(app.app_state().node_store.file_nodes.len(), 1);
}

fn center_of(node: &egui_kittest::kittest::Node<'_>) -> egui::Pos2 {
    let bounds = node.raw_bounds().expect("the widget has bounds");
    egui::pos2((bounds.x0 + bounds.x1) as f32 / 2.0, (bounds.y0 + bounds.y1) as f32 / 2.0)
}

/// One frame's worth of what keeps the tray up to date, without a window.
fn tick(state: &mut spatialcoding::state::AppState) {
    spatialcoding::workspace::poll_lsp(state);
    spatialcoding::workspace::refresh_relations(state);
    spatialcoding::trace::reach::refresh(state);
}

/// Ticks until the servers and the reading have been quiet for a while.
fn settle(state: &mut spatialcoding::state::AppState, what: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1200);
    let mut quiet = 0;
    while quiet < 50 {
        assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
        tick(state);
        quiet = if spatialcoding::trace::actions::is_loading(state) { 0 } else { quiet + 1 };
    }
}

fn run_command(state: &mut spatialcoding::state::AppState, id: &str, args: serde_json::Value) -> serde_json::Value {
    spatialcoding::commands::run(state, id, &args).unwrap_or_else(|why| panic!("{id}: {why}"))
}

/// Picks `key` in the column and answers with the state.
fn pick(state: &mut spatialcoding::state::AppState, key: &str) -> serde_json::Value {
    let trace = state.trace.as_mut().expect("the tray is open");
    trace.select(Some(spatialcoding::model::ConstructKey::new(key)));
    spatialcoding::trace::actions::describe(state)
}

/// The replays of chapter 05 on the repository they were recorded on, with
/// the real rust-analyzer and only the starting file on the canvas:
/// `SPATIALCODING_FIXTURES=~/.cache/spatialcoding-fixtures cargo test --test e2e -- --ignored the_replays_on_ripgrep --nocapture`.
#[test]
#[ignore = "needs ripgrep at 9d738ad0c009 in SPATIALCODING_FIXTURES and rust-analyzer; takes minutes"]
fn the_replays_on_ripgrep_with_only_the_starting_file_open() {
    use spatialcoding::trace::actions::describe;

    let fixtures = std::env::var_os("SPATIALCODING_FIXTURES").expect("SPATIALCODING_FIXTURES is not set");
    let root = std::fs::canonicalize(std::path::Path::new(&fixtures).join("ripgrep@9d738ad0c009")).expect("the ripgrep checkout");
    let mut state = spatialcoding::state::AppState { loaded_dir: Some(root.clone()), ..Default::default() };
    const PARSE: &str = "crates/core/flags/parse.rs";
    spatialcoding::workspace::open_file(&mut state, &root.join(PARSE));

    // D10: the column is loading before it lists anything.
    run_command(&mut state, "trace:explore", json!({ "key": PARSE, "direction": "callers" }));
    tick(&mut state);
    let first = describe(&state);
    assert_eq!((first["loading"].as_bool(), first["rows"].as_array().map(Vec::len)), (Some(true), Some(0)), "the answers are still coming");
    settle(&mut state, "the callers of parse.rs");

    // D7: who uses parse.rs. Its callers are all in files that are not open.
    let callers = describe(&state);
    let rows: Vec<&str> = callers["rows"].as_array().unwrap().iter().filter_map(|row| row.as_str()).collect();
    assert_eq!(callers["closed_rows"].as_array().unwrap().len(), rows.len());
    assert!(rows.contains(&"crates/core/main.rs::run()") && rows.contains(&"crates/core/main.rs::main()"), "{rows:?}");
    let main = pick(&mut state, "crates/core/main.rs::main()");
    assert_eq!((&main["members"], &main["call_site"]), (&json!({ "shown": 1, "total": 46 }), &json!({ "index": 1, "count": 1 })), "main: 1 of 46 and 1/1, as recorded");
    // run() names ParseResult in its signature and matches its three
    // variants: the enum and each variant are touched, in four places.
    let run = pick(&mut state, "crates/core/main.rs::run()");
    assert_eq!((&run["members"], &run["call_site"]), (&json!({ "shown": 4, "total": 46 }), &json!({ "index": 1, "count": 4 })), "run: 4 of 46 and 1/4, as recorded");

    // What parse.rs uses: HiArgs, through the one member that names it.
    run_command(&mut state, "trace:dependencies", json!({}));
    settle(&mut state, "the dependencies of parse.rs");
    const HIARGS: &str = "crates/core/flags/hiargs.rs::HiArgs";
    let hiargs = pick(&mut state, HIARGS);
    assert_eq!((&hiargs["members"], &hiargs["call_site"]), (&json!({ "shown": 1, "total": 46 }), &json!({ "index": 1, "count": 2 })), "HiArgs: 1 of 46 and 1/2, as recorded");
    {
        let scene = spatialcoding::trace::actions::scene_of(&state);
        let trace = state.trace.as_ref().unwrap();
        let shown = spatialcoding::trace::visible_members(&scene, trace.frame(), &trace.options).shown;
        assert_eq!(shown.iter().map(|key| key.as_str()).collect::<Vec<_>>(), ["crates/core/flags/parse.rs::parse()"], "its only member is parse");
    }
    // Letting go of the focus shows every member that uses something again.
    run_command(&mut state, "trace:nextCallSite", json!({}));
    let released = run_command(&mut state, "trace:clearFocus", json!({}));
    assert!(released["members"]["shown"].as_u64().unwrap() > 1 && released["focus"].is_null());

    // D1: a trail of three steps through closed files, and back to the second.
    pick(&mut state, HIARGS);
    run_command(&mut state, "trace:stepIn", json!({}));
    settle(&mut state, "what HiArgs uses");
    let second = run_command(&mut state, "trace:nextCallSite", json!({}));
    assert_eq!((second["primary"].as_str(), &second["call_site"]), (Some(HIARGS), &json!({ "index": 2, "count": 2 })), "read from parse.rs, the step before");
    let next = second["rows"].as_array().unwrap().first().and_then(|row| row.as_str()).expect("HiArgs uses something").to_owned();
    pick(&mut state, &next);
    let third = run_command(&mut state, "trace:stepIn", json!({}));
    assert_eq!(third["trail"], json!([PARSE, HIARGS, next]));
    let back = run_command(&mut state, "trace:back", json!({}));
    assert_eq!((back["primary"].as_str(), back["trail"].as_array().map(Vec::len)), (Some(HIARGS), Some(2)));
    assert_eq!(back["call_site"], json!({ "index": 1, "count": back["call_site"]["count"] }), "the place it had when it was left: the picked row's first");

    assert_eq!(state.node_store.file_nodes.len(), 1, "nothing else was opened");
    println!("callers of parse.rs: {}; dependencies: {}; closed files read: {}", rows.len(), released["dependencies"], released["closed_files"]);
}

/// The lists of the tray are worked out when something they are read of
/// changes, not on every frame: a count of the times, not a time. The
/// relations are worked out on a worker thread, so a change to the edges or
/// to a file's text is seen on the frame that takes the worker's answer in.
#[test]
fn a_still_frame_works_nothing_out_and_each_change_is_seen_once_worked_out() {
    let World { mut app, _fx, run, .. } = world();
    explore(&mut app, "src/parse.rs", "callers");
    app.run();
    let count = |app: &App| app.app_state().trace_view.count;
    let still = count(&app);
    for _ in 0..8 {
        app.step();
    }
    assert_eq!(count(&app), still, "eight frames with nothing changed");
    assert_eq!(describe(&mut app)["rows"], json!(["src/entry.rs::main()", "src/run.rs::run()"]));
    assert_eq!(count(&app), still, "a command that only reads");

    // The tray's own state.
    press(&mut app, Key::J);
    app.step();
    assert_eq!(count(&app), still + 1, "a row picked");
    assert!(spatialcoding::trace::actions::on_canvas(app.app_state()).unwrap().focus.is_some(), "the canvas marks the picked row");
    app.step();
    assert_eq!(count(&app), still + 1);

    // The relations: one more use of `eps`, from run.rs.
    let parse = app.app_state().node_store.file_nodes.values().find(|node| node.path.ends_with("src/parse.rs")).unwrap().id;
    uses(&mut app, run, 6, 11, parse, 4);
    app.settle_relations();
    assert_eq!(count(&app), still + 2, "an edge added, worked out once");
    assert_eq!(describe(&mut app)["calls"], 6, "one more place than the five before: {}", describe(&mut app));

    // The text of an open file.
    let text = format!("{RUN}\npub fn more() {{\n    parse::zeta();\n}}\n");
    app.app_state_mut().node_store.replace_content(run, text);
    app.settle_relations();
    assert!(count(&app) > still + 2, "a file edited");
    let after = count(&app);
    app.step();
    app.step();
    assert_eq!(count(&app), after);
}

/// While a language server answers about the open files, the closed files
/// are not read again for each answer: the answers are waited for, a quarter
/// of a second at most. The reading runs on its own thread here, as in the
/// app, and the count is of readings started, not of time.
#[test]
fn the_answers_of_a_server_that_is_indexing_start_few_readings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    crate::perf::indexing_fixture_of(&root, 6, 12);
    let mut app = app();
    app.app_state_mut().reach.inline = false;
    app.state_mut().open_folder(root);
    app.run();
    let paths: Vec<std::path::PathBuf> = spatialcoding::workspace::folder_text_files(app.app_state()).iter().step_by(2).cloned().collect();
    spatialcoding::workspace::open_files(app.app_state_mut(), &paths);
    let before = app.app_state().deps.answers();
    let start = std::time::Instant::now();
    explore(&mut app, "src/group_0/file_1.rs", "callers");
    let mut settled = 0;
    while settled < 20 {
        assert!(start.elapsed() < std::time::Duration::from_secs(60), "the tray did not settle");
        app.step();
        std::thread::sleep(std::time::Duration::from_millis(4));
        let state = app.app_state();
        settled = if state.deps.is_waiting() || spatialcoding::trace::actions::is_loading(state) { 0 } else { settled + 1 };
    }
    let state = app.app_state();
    let (told, started) = (state.deps.answers() - before, state.reach.started);
    // One to begin with, one for each quarter of a second, and the ones that
    // follow the files handed to the server and its last answer.
    let most = 4 + start.elapsed().as_millis() as u64 / 250;
    println!("readings {started} for {told} telling answers, at most {most}");
    assert!(told >= 10, "the server told of uses: {told}");
    assert!(started <= most, "{started} readings for {told} answers that told of a use, in {:?}", start.elapsed());
    assert!(started < told, "{started} readings for {told} answers");
    let rows = describe(&mut app);
    assert_eq!(rows["loading"], false);
    // What was read in the end is what the answers said.
    assert!(app.app_state().reach.reading().is_some());
}

/// The tray is chrome: at Classic, where the canvas paints code in GitHub
/// Dark, the code of a tray card keeps the design's palette and monospace.
#[test]
fn the_trace_tray_keeps_its_palette_in_classic() {
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::highlight::palette::{SyntaxPalette, TokenClass};
    let mut w = world();
    explore(&mut w.app, "src/parse.rs", "callers");
    w.app.app_state_mut().settings.canvas_mode = CanvasMode::Classic;
    w.app.run();
    let canvas = w.app.app_state().canvas_rect;
    let keyword = SyntaxPalette::Etchpad.class_color(TokenClass::Keyword);
    let mut tray_keywords = 0;
    for shape in frame_shapes(&w.app) {
        let egui::Shape::Text(text) = shape else { continue };
        if text.pos.y < canvas.bottom() {
            continue;
        }
        for section in &text.galley.job.sections {
            if text.galley.job.text.get(section.byte_range.clone()).map(str::trim) == Some("pub") {
                assert_eq!(section.format.color, keyword, "a keyword of the tray is in the design's palette");
                assert_eq!(section.format.font_id.family, egui::FontFamily::Monospace);
                tray_keywords += 1;
            }
        }
    }
    assert!(tray_keywords > 0, "the tray shows code");
}
