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
    assert!(shown(&w.app, "No callers in the 5 open files"));
    assert!(shown(&w.app, "Callers \u{b7} 0"), "settled, so zero is true");

    // While the indexer waits, an empty column is a column still loading.
    let fx = fixture();
    let mut app = app_with(&fx);
    spatialcoding::workspace::open_file(app.app_state_mut(), &fx.path("src/main.rs"));
    spatialcoding::commands::run(app.app_state_mut(), "trace:explore", &json!({ "key": "src/main.rs::main()" })).unwrap();
    app.step();
    assert!(app.app_state().deps.is_waiting(), "the servers have not answered yet");
    assert!(shown(&app, "Loading\u{2026}"), "waiting for the servers");
    assert!(app.query_by_label("No callers in the 1 open files").is_none());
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
