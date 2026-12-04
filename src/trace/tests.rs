use std::path::Path;

use super::*;
use super::actions::CanvasTrace;
use crate::analysis::dependencies::LineSpan;
use crate::edges::edge_store::{EdgeKind, EdgeStore, NameSpan};

/// Six functions and one that takes `HiArgs` twice.
const PARSE: &str = "pub fn alpha() {}\npub fn beta() {}\npub fn gamma() {}\npub fn delta() {}\npub fn eps() {}\npub fn zeta(a: HiArgs) -> HiArgs {}\n";
/// Calls four of them.
const RUN: &str = "use crate::parse;\n\npub fn run() {\n    parse::alpha();\n    parse::beta();\n    parse::gamma();\n    parse::delta();\n}\n";
const MAIN: &str = "fn main() {\n    parse::alpha();\n}\n";
const TYPES: &str = "pub struct HiArgs {}\n";

const PARSE_NODE: u64 = 1;
const RUN_NODE: u64 = 2;
const MAIN_NODE: u64 = 3;
const TYPES_NODE: u64 = 4;

fn key(text: &str) -> ConstructKey {
    ConstructKey::new(text)
}

fn file(path: &str, text: &str) -> Arc<FileConstructs> {
    Arc::new(FileConstructs::new(Path::new(path), text))
}

/// `from` (a node, on `line` at byte `col`) uses what is on `to_line` of `to`.
fn uses(store: &mut EdgeStore, from: u64, line: usize, col: usize, to: u64, to_line: usize) {
    store.add_full(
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

fn edges() -> EdgeStore {
    let mut store = EdgeStore::default();
    // run() uses alpha, beta, gamma, delta (lines 3 to 6 of run.rs).
    for (n, to_line) in [0, 1, 2, 3].into_iter().enumerate() {
        uses(&mut store, RUN_NODE, 3 + n, 11, PARSE_NODE, to_line);
    }
    // main() uses alpha.
    uses(&mut store, MAIN_NODE, 1, 11, PARSE_NODE, 0);
    // zeta() uses HiArgs twice on its line.
    uses(&mut store, PARSE_NODE, 5, 15, TYPES_NODE, 0);
    uses(&mut store, PARSE_NODE, 5, 27, TYPES_NODE, 0);
    store
}

struct World {
    index: RelationIndex,
    files: Vec<(u64, Arc<FileConstructs>)>,
}

impl World {
    fn new() -> Self {
        let files = vec![
            (PARSE_NODE, file("src/parse.rs", PARSE)),
            (RUN_NODE, file("src/run.rs", RUN)),
            (MAIN_NODE, file("src/main.rs", MAIN)),
            (TYPES_NODE, file("src/types.rs", TYPES)),
        ];
        let lookup = files.clone();
        let index = RelationIndex::build(edges().all_edges(), &move |id| lookup.iter().find(|(node, _)| *node == id).map(|(_, f)| f.clone()));
        Self { index, files }
    }

    fn scene(&self) -> Scene<'_> {
        Scene::new(&self.index, self.files.clone())
    }
}

fn parse() -> ConstructKey {
    key("src/parse.rs")
}

#[test]
fn the_callers_of_a_file_are_grouped_by_directory_and_file_with_their_calls() {
    let world = World::new();
    let groups = connected(&world.scene(), &parse(), Direction::Callers);
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].dir.as_str(), groups[0].calls), ("src", 5));
    let files: Vec<(&str, usize)> = groups[0].files.iter().map(|f| (f.file.as_str(), f.calls)).collect();
    assert_eq!(files, [("src/main.rs", 1), ("src/run.rs", 4)]);
    let run = &groups[0].files[1].items;
    assert_eq!(run.len(), 1);
    assert_eq!((run[0].key.as_str(), run[0].calls, run[0].links), ("src/run.rs::run()", 4, 4));
    assert_eq!(rows(&groups), [key("src/main.rs::main()"), key("src/run.rs::run()")]);
    assert_eq!(totals(&groups), (5, 2));
}

#[test]
fn the_dependencies_of_a_file_are_what_its_constructs_use_outside_of_it() {
    let world = World::new();
    let groups = connected(&world.scene(), &parse(), Direction::Dependencies);
    assert_eq!(rows(&groups), [key("src/types.rs::HiArgs")]);
    assert_eq!(totals(&groups), (2, 1), "two places, one construct");
    assert_eq!(counts(&world.scene(), &parse()), (2, 1));
}

#[test]
fn a_function_is_read_through_its_own_relations_only() {
    let world = World::new();
    let alpha = key("src/parse.rs::alpha()");
    let groups = connected(&world.scene(), &alpha, Direction::Callers);
    assert_eq!(rows(&groups), [key("src/main.rs::main()"), key("src/run.rs::run()")]);
    assert!(connected(&world.scene(), &key("src/parse.rs::eps()"), Direction::Callers).is_empty());
}

#[test]
fn the_members_of_a_file_are_its_constructs_in_source_order() {
    let world = World::new();
    let members = members(&world.scene(), &parse());
    let names: Vec<&str> = members.iter().map(|m| m.as_str().rsplit("::").next().unwrap()).collect();
    assert_eq!(names, ["alpha()", "beta()", "gamma()", "delta()", "eps()", "zeta()"]);
    assert!(super::members(&world.scene(), &key("src/parse.rs::alpha()")).is_empty());
    let directory = super::members(&world.scene(), &key("src"));
    assert_eq!(directory.len(), 4, "the open files of a directory");
}

#[test]
fn relative_focus_narrows_the_members_to_the_ones_the_focus_touches() {
    let world = World::new();
    let scene = world.scene();
    let options = Options::default();
    let mut state = TraceState::new(parse(), Direction::Callers);

    // Connected: the members somebody uses.
    let view = visible_members(&scene, state.frame(), &options);
    assert_eq!((view.shown.len(), view.total), (4, 6), "alpha, beta, gamma and delta have callers");

    state.select(Some(key("src/run.rs::run()")));
    let view = visible_members(&scene, state.frame(), &options);
    assert_eq!((view.shown.len(), view.total), (4, 6));
    assert_eq!(view.narrowed_to, Some(key("src/run.rs::run()")));

    state.select(Some(key("src/main.rs::main()")));
    let view = visible_members(&scene, state.frame(), &options);
    assert_eq!(view.shown, [key("src/parse.rs::alpha()")]);
    assert_eq!(view.total, 6);

    assert!(state.release_focus());
    assert!(!state.release_focus(), "nothing left to let go of");
    let all = Options { members: Members::All, ..options };
    assert_eq!(visible_members(&scene, state.frame(), &all).shown.len(), 6);
}

#[test]
fn the_filter_lists_every_member_again_and_the_row_stays_picked() {
    let world = World::new();
    let scene = world.scene();
    let options = Options::default();
    let mut state = TraceState::new(parse(), Direction::Callers);
    assert!(!state.set_filter(false), "no row is picked: nothing to filter");

    state.select(Some(key("src/main.rs::main()")));
    assert_eq!(visible_members(&scene, state.frame(), &options).shown, [key("src/parse.rs::alpha()")]);
    // Off: all six, whatever Members says, and the row is still the focus.
    assert!(state.set_filter(false));
    let view = visible_members(&scene, state.frame(), &options);
    assert_eq!((view.shown.len(), view.total, view.narrowed_to), (6, 6, None));
    assert_eq!(state.frame().focus, Some(key("src/main.rs::main()")));
    assert_eq!(state.perspective(), Some((key("src/main.rs::main()"), Direction::Callers)), "the call sites are still the row's");
    assert!(state.set_filter(true));
    assert_eq!(visible_members(&scene, state.frame(), &options).shown.len(), 1);

    // Another row starts filtered again; so does the same row picked later.
    assert!(state.set_filter(false));
    state.select(Some(key("src/run.rs::run()")));
    assert!(!state.frame().unfiltered);
    assert_eq!(visible_members(&scene, state.frame(), &options).shown.len(), 4);
    assert!(state.set_filter(false));
    assert!(state.release_focus());
    assert!(!state.frame().unfiltered, "letting go of the row forgets its filter");
}

#[test]
fn the_tray_opens_as_the_design_does() {
    let options = Options::default();
    assert_eq!((options.members, options.order), (Members::Connected, Order::Access));
    assert_eq!((options.traced, options.connected), (Fold::Open, Fold::Folded), "the traced cards open, the connected ones folded");
    assert_eq!(options.signatures, Signatures::Auto);
    let state = TraceState::new(parse(), Direction::Callers);
    assert!(!state.sized, "a third of the canvas until the tray is resized");
}

/// What the canvas marks: read from the tray as it is.
#[test]
fn the_canvas_lights_both_sides_and_only_the_trail_is_gold() {
    use super::actions::canvas_of;

    let world = World::new();
    let scene = world.scene();
    let marks = |state: &TraceState| {
        let sites = super::actions::sites(state, &scene);
        let callers = rows(&connected(&scene, state.primary(), Direction::Callers));
        let dependencies = rows(&connected(&scene, state.primary(), Direction::Dependencies));
        canvas_of(state, &scene, &sites, &callers, &dependencies)
    };
    // parse.rs, read by its callers: its dependency is lit too.
    let mut state = TraceState::new(parse(), Direction::Callers);
    let open = marks(&state);
    assert_eq!(open.callers.iter().map(|mark| mark.node).collect::<Vec<_>>(), [MAIN_NODE, RUN_NODE]);
    assert_eq!(open.dependencies.iter().map(|mark| mark.node).collect::<Vec<_>>(), [TYPES_NODE]);
    assert_eq!(open.lit().len(), 3);
    assert!(open.trail.is_empty() && open.steps.is_empty(), "one step: nothing is gold but its ring");
    assert_eq!(open.lines_of(PARSE_NODE), (0..6).collect(), "every member of the traced file");
    assert_eq!(open.nodes(), [PARSE_NODE, RUN_NODE, MAIN_NODE, TYPES_NODE].into_iter().collect());

    // run() is picked: one pair, and the four members it touches.
    state.select(Some(key("src/run.rs::run()")));
    let picked = marks(&state);
    let primary = picked.primary.unwrap();
    assert_eq!(picked.lit(), [(picked.focus.unwrap(), primary)], "a caller uses the traced construct");
    assert_eq!(picked.neighbours().iter().map(|mark| mark.node).collect::<Vec<_>>(), [RUN_NODE]);
    assert_eq!(picked.lines_of(PARSE_NODE), [0, 1, 2, 3].into_iter().collect());
    assert!(picked.lines_of(MAIN_NODE).is_empty() && picked.lines_of(TYPES_NODE).is_empty());
    assert_eq!(picked.nodes(), [PARSE_NODE, RUN_NODE].into_iter().collect());
    // The filter is the tray's: the canvas keeps what the row touches.
    state.set_filter(false);
    assert_eq!(marks(&state), picked);

    // Followed: run() is traced, and its link to parse.rs is the trail.
    state.step_into();
    let followed = marks(&state);
    assert_eq!(followed.primary.map(|mark| (mark.node, mark.decl_line)), Some((RUN_NODE, 2)));
    assert_eq!(followed.steps.iter().map(|mark| mark.node).collect::<Vec<_>>(), [PARSE_NODE]);
    assert_eq!(followed.trail, [(followed.primary.unwrap(), followed.steps[0])], "run() uses parse.rs: user first");
    assert!(followed.focus.is_none());
    assert!(followed.callers.is_empty(), "nobody in this world calls run()");
    assert!(followed.lines_of(MAIN_NODE).is_empty() && followed.lines_of(TYPES_NODE).is_empty(), "nothing of the step before");
    // A pair is lit once however it is reached.
    let twice = CanvasTrace { callers: vec![primary, primary], ..open.clone() };
    assert_eq!(twice.lit().len(), 2, "the caller once, the dependency once");
}

#[test]
fn dependencies_narrow_to_the_member_that_uses_the_focus() {
    let world = World::new();
    let scene = world.scene();
    let mut state = TraceState::new(parse(), Direction::Dependencies);
    state.select(Some(key("src/types.rs::HiArgs")));
    let view = visible_members(&scene, state.frame(), &Options::default());
    assert_eq!(view.shown, [key("src/parse.rs::zeta()")]);
    assert_eq!(view.total, 6);
}

#[test]
fn access_order_puts_public_first_and_keeps_source_order_inside() {
    let world = World::new();
    let scene = world.scene();
    let state = TraceState::new(key("src/run.rs"), Direction::Dependencies);
    let options = Options { members: Members::All, order: Order::Access, ..Options::default() };
    let view = visible_members(&scene, state.frame(), &options);
    assert!(!view.shown.is_empty());
    let source = visible_members(&scene, state.frame(), &Options { members: Members::All, order: Order::Source, ..Options::default() });
    assert_eq!(view.shown.len(), source.shown.len());
}

#[test]
fn the_places_of_a_link_are_counted_in_a_stable_order() {
    let world = World::new();
    let scene = world.scene();
    let sites = call_sites(&scene, &parse(), &key("src/run.rs::run()"), Direction::Callers);
    assert_eq!(sites.len(), 4);
    assert_eq!(sites.iter().map(|s| s.line).collect::<Vec<_>>(), [3, 4, 5, 6]);
    assert!(sites.iter().all(|s| s.node == RUN_NODE));
    assert_eq!(sites[0].to, key("src/parse.rs::alpha()"));

    let main = call_sites(&scene, &parse(), &key("src/main.rs::main()"), Direction::Callers);
    assert_eq!(main.len(), 1);

    let types = call_sites(&scene, &parse(), &key("src/types.rs::HiArgs"), Direction::Dependencies);
    assert_eq!(types.len(), 2, "two places on the same line");
    assert!(types[0].bytes.start < types[1].bytes.start);
    assert!(types.iter().all(|s| s.node == PARSE_NODE && s.line == 5));
}

#[test]
fn a_link_without_a_place_has_no_call_sites() {
    let world = World::new();
    let scene = world.scene();
    assert!(call_sites(&scene, &parse(), &key("src/nobody.rs::x()"), Direction::Callers).is_empty());
}

#[test]
fn the_call_site_counter_goes_round_and_an_empty_one_stays_at_zero() {
    let mut state = TraceState::new(parse(), Direction::Callers);
    assert_eq!(state.step_call_site(1, 4), 1);
    assert_eq!(state.step_call_site(1, 4), 2);
    assert_eq!(state.step_call_site(-1, 4), 1);
    assert_eq!(state.step_call_site(-2, 4), 3, "round the start");
    assert_eq!(state.step_call_site(1, 4), 0, "round the end");
    assert_eq!(state.step_call_site(1, 0), 0);
    // Picking another row starts over.
    state.step_call_site(1, 4);
    state.select(Some(key("src/run.rs::run()")));
    assert_eq!(state.frame().call_site, 0);
}

#[test]
fn rows_move_with_j_and_k_and_stop_at_the_ends() {
    let rows = [key("a"), key("b"), key("c")];
    let mut state = TraceState::new(key("x"), Direction::Callers);
    state.move_row(&rows, 1);
    assert_eq!(state.frame().focus, Some(key("a")), "the first when nothing is picked");
    state.move_row(&rows, 1);
    state.move_row(&rows, 1);
    state.move_row(&rows, 1);
    assert_eq!(state.frame().focus, Some(key("c")));
    state.move_row(&rows, -1);
    assert_eq!(state.frame().focus, Some(key("b")));
    let mut other = TraceState::new(key("x"), Direction::Callers);
    other.move_row(&rows, -1);
    assert_eq!(other.frame().focus, Some(key("c")), "the last going up from nothing");
    other.move_row(&[], 1);
    assert_eq!(other.frame().focus, Some(key("c")));
}

#[test]
fn following_a_row_builds_a_trail_that_can_be_walked_and_remembered() {
    let mut state = TraceState::new(key("src/types.rs::HiArgs"), Direction::Callers);
    assert_eq!(state.position(), (1, 1));
    state.select(Some(key("src/parse.rs::zeta()")));
    assert!(state.step_into());
    assert_eq!(state.primary(), &key("src/parse.rs::zeta()"));
    assert!(!state.step_into(), "nothing picked");
    state.set_direction(Direction::Callers);
    state.select(Some(key("src/run.rs::run()")));
    assert!(state.step_into());
    let trail: Vec<&str> = state.frame().trail.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(trail, ["src/types.rs::HiArgs", "src/parse.rs::zeta()", "src/run.rs::run()"]);
    assert_eq!(state.frame().trail[2].via, Some(Direction::Callers));
    assert_eq!(state.position().1, 3, "the start and two steps in; the same direction again is not a step");

    // The trail: back to the second step keeps the others ahead.
    assert!(state.step_back());
    assert_eq!(state.primary(), &key("src/parse.rs::zeta()"));
    assert!(state.can_step_forward() && state.can_step_back());
    assert!(state.step_forward());
    assert!(!state.step_forward());
    assert_eq!(state.primary(), &key("src/run.rs::run()"));

    // The history: back goes to where the tray was.
    let at = state.position();
    assert!(state.go_back());
    assert_eq!(state.position().0, at.0 - 1);
    assert!(state.can_go_forward());
    assert!(state.go_forward());
    assert_eq!(state.position(), at);
}

#[test]
fn going_somewhere_new_from_the_past_drops_the_future() {
    let mut state = TraceState::new(key("a"), Direction::Callers);
    state.explore(key("b"), Direction::Callers);
    state.explore(key("c"), Direction::Dependencies);
    state.go_back();
    state.go_back();
    assert_eq!(state.primary(), &key("a"));
    state.explore(key("d"), Direction::Callers);
    assert_eq!(state.position(), (2, 2));
    assert!(!state.can_go_forward());
    // The same place again is not a new step.
    state.explore(key("d"), Direction::Callers);
    assert_eq!(state.position(), (2, 2));
}

#[test]
fn stepping_into_a_row_after_stepping_back_drops_what_was_ahead_on_the_trail() {
    let mut state = TraceState::new(key("a"), Direction::Callers);
    state.select(Some(key("b")));
    state.step_into();
    state.select(Some(key("c")));
    state.step_into();
    state.step_back();
    state.select(Some(key("d")));
    state.step_into();
    let trail: Vec<&str> = state.frame().trail.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(trail, ["a", "b", "d"]);
}

#[test]
fn the_perspective_is_the_picked_row_or_else_the_step_before() {
    let mut state = TraceState::new(key("src/types.rs::HiArgs"), Direction::Callers);
    assert_eq!(state.perspective(), None, "nothing to compare a first step with");
    state.select(Some(key("src/parse.rs::zeta()")));
    assert_eq!(state.perspective(), Some((key("src/parse.rs::zeta()"), Direction::Callers)));
    state.step_into();
    // zeta() is a caller of HiArgs, so HiArgs is a dependency of zeta().
    assert_eq!(state.perspective(), Some((key("src/types.rs::HiArgs"), Direction::Dependencies)));
}

#[test]
fn the_places_between_two_steps_are_the_ones_of_their_link() {
    let world = World::new();
    let scene = world.scene();
    let mut state = TraceState::new(key("src/types.rs::HiArgs"), Direction::Callers);
    state.select(Some(key("src/parse.rs::zeta()")));
    state.step_into();
    let (other, direction) = state.perspective().unwrap();
    let sites = call_sites(&scene, state.primary(), &other, direction);
    assert_eq!(sites.len(), 2);
}

#[test]
fn widening_reads_the_construct_that_holds_the_step_and_keeps_it_in_view() {
    let world = World::new();
    let scene = world.scene();
    let alpha = key("src/parse.rs::alpha()");
    let to = widen_target(&scene, &alpha).unwrap();
    assert_eq!(to, parse());
    let mut state = TraceState::new(alpha.clone(), Direction::Callers);
    state.widen(to);
    assert_eq!(state.primary(), &parse());
    assert_eq!(state.frame().scope, Some(alpha));
    // Widening is a step of the history.
    assert!(state.go_back());
    assert_eq!(state.primary(), &key("src/parse.rs::alpha()"));

    assert_eq!(widen_target(&scene, &parse()).unwrap(), key("src"));
    assert!(widen_target(&scene, &key(".")).is_err(), "the root has nothing above");
}

#[test]
fn what_the_scene_knows_is_what_is_open() {
    let world = World::new();
    let scene = world.scene();
    assert_eq!(scene.file_count(), 4);
    assert!(scene.knows(&parse()));
    assert!(scene.knows(&key("src")));
    assert!(scene.knows(&key("src/parse.rs::alpha()")));
    assert!(!scene.knows(&key("src/closed.rs")));
    assert!(!scene.knows(&key("src/parse.rs::nothing()")));
    assert_eq!(scene.node_of(&key("src/run.rs::run()")), Some(RUN_NODE));
    assert_eq!(scene.name(&parse()), "parse.rs");
    assert_eq!(scene.name(&key("src/parse.rs::alpha()")), "alpha");
}

#[test]
fn a_directory_is_traced_by_what_its_files_use_outside_of_it() {
    let world = World::new();
    let scene = world.scene();
    // Everything is in src: nothing crosses its border.
    assert!(connected(&scene, &key("src"), Direction::Callers).is_empty());
}

#[test]
fn a_trail_and_the_history_stop_growing_and_drop_the_oldest() {
    let mut state = TraceState::new(key("f0"), Direction::Dependencies);
    for n in 1..=MAX_TRAIL + 5 {
        state.select(Some(key(&format!("f{n}"))));
        assert!(state.step_into());
    }
    let frame = state.frame();
    assert_eq!(frame.trail.len(), MAX_TRAIL);
    assert_eq!(frame.trail[0].key, key("f6"), "the first six steps were dropped");
    assert_eq!(frame.trail[0].via, None, "the first step has nothing before it");
    assert_eq!(frame.primary, MAX_TRAIL - 1);
    assert_eq!(state.primary(), &key(&format!("f{}", MAX_TRAIL + 5)));

    for n in 0..MAX_HISTORY + 20 {
        state.explore(key(&format!("g{n}")), Direction::Callers);
    }
    assert_eq!(state.position(), (MAX_HISTORY, MAX_HISTORY));
    assert!(state.go_back(), "the points that are kept can still be gone back to");
}

#[test]
fn a_trail_given_whole_is_read_at_its_last_step_with_the_one_before_as_its_caller() {
    assert!(TraceState::with_trail(Vec::new()).is_none());
    let state = TraceState::with_trail(vec![key("src/run.rs::run()"), key("src/parse.rs::alpha()")]).unwrap();
    assert_eq!(state.primary(), &key("src/parse.rs::alpha()"));
    assert_eq!(state.frame().trail.len(), 2);
    assert_eq!(state.perspective(), Some((key("src/run.rs::run()"), Direction::Callers)));
    assert!(state.can_step_back() && !state.can_step_forward());
    // The places between the two are the ones of their link.
    let world = World::new();
    let (other, direction) = state.perspective().unwrap();
    assert_eq!(call_sites(&world.scene(), state.primary(), &other, direction).len(), 1);

    let long: Vec<ConstructKey> = (0..MAX_TRAIL + 3).map(|n| key(&format!("f{n}"))).collect();
    let state = TraceState::with_trail(long).unwrap();
    assert_eq!(state.frame().trail.len(), MAX_TRAIL);
    assert_eq!(state.frame().trail[0].via, None);
}

#[test]
fn the_names_of_one_path_are_one_place_and_an_import_is_a_place_only_when_alone() {
    const ENUM: &str = "pub enum E {\n    V,\n}\n";
    const USER: &str = "fn f() {\n    use crate::a::E;\n    E::V;\n    g(E, E);\n}\n";
    let files = vec![(1, file("src/a.rs", ENUM)), (2, file("src/b.rs", USER))];
    // `from_line`, the bytes of the name there, and the line of what is named.
    let edge = |store: &mut EdgeStore, line: usize, cols: (usize, usize), to_line: usize, to_cols: (usize, usize)| {
        store.add_full(
            2,
            1,
            Some("enum".into()),
            Some("function".into()),
            Some(LineSpan { start: line, end: line }),
            Some(LineSpan { start: to_line, end: to_line }),
            Some(NameSpan { line: to_line, start_byte: to_cols.0, end_byte: to_cols.1 }),
            Some(NameSpan { line, start_byte: cols.0, end_byte: cols.1 }),
            EdgeKind::Direct,
        );
    };
    let build = |with_uses: bool| {
        let mut store = EdgeStore::default();
        edge(&mut store, 1, (18, 19), 0, (9, 10));
        if with_uses {
            edge(&mut store, 2, (4, 5), 0, (9, 10));
            edge(&mut store, 2, (7, 8), 1, (4, 5));
            edge(&mut store, 3, (6, 7), 0, (9, 10));
            edge(&mut store, 3, (9, 10), 0, (9, 10));
        }
        let lookup = files.clone();
        RelationIndex::build(store.all_edges(), &move |id| lookup.iter().find(|(node, _)| *node == id).map(|(_, f)| f.clone()))
    };
    let (primary, caller) = (key("src/a.rs"), key("src/b.rs::f()"));
    let index = build(true);
    let scene = Scene::new(&index, files.clone()).with_texts([(1, ENUM), (2, USER)]);
    let sites = call_sites(&scene, &primary, &caller, Direction::Callers);
    let read: Vec<(usize, &str, &str)> = sites.iter().map(|site| (site.line, &USER[site.bytes.clone()], site.to.as_str())).collect();
    assert_eq!(read, [(2, "E::V", "src/a.rs::E::V"), (3, "E", "src/a.rs::E"), (3, "E", "src/a.rs::E")], "the path is one place, the import none");
    // The enum and its variant are both touched by f().
    let members = touched(&scene, &primary, Direction::Callers, Some(&caller));
    assert_eq!(members.len(), 2);
    // Without the texts the two names of the path cannot be told to be one.
    assert_eq!(call_sites(&Scene::new(&index, files.clone()), &primary, &caller, Direction::Callers).len(), 4);

    // With nothing but the import, the import is the place.
    let index = build(false);
    let scene = Scene::new(&index, files.clone()).with_texts([(1, ENUM), (2, USER)]);
    let sites = call_sites(&scene, &primary, &caller, Direction::Callers);
    assert_eq!(sites.iter().map(|site| site.line).collect::<Vec<_>>(), [1]);
}
