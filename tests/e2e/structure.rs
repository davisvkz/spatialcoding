//! The diff by construct in the Changes panel: changed scopes, filters, the
//! Before reading, story traces and isolating the change on the canvas.

use std::process::Command;

use egui_kittest::kittest::Queryable;
use spatialcoding::git::structural::{AccessFilter, ChangeState, KindFilter};
use spatialcoding::ui::structure_panel::Isolate;

use crate::common::*;

const MAIN_BEFORE: &str = "mod util;\n\nfn main() {\n    util::hello();\n}\n";
const UTIL_BEFORE: &str = "pub fn hello() {}\n";

/// The demo project committed, then edited as `main` and `util` say (`None`
/// leaves a file as it was committed).
fn repo_with(main: Option<&str>, util: Option<&str>) -> Fixture {
    let fx = fixture();
    let git = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(&fx.root).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    };
    std::fs::write(fx.path("src/main.rs"), MAIN_BEFORE).unwrap();
    std::fs::write(fx.path("src/util.rs"), UTIL_BEFORE).unwrap();
    git(&["init", "-q", "-b", "trunk"]);
    git(&["add", "Cargo.toml", "README.md", "src", "web"]);
    git(&["-c", "user.name=T", "-c", "user.email=t@e", "commit", "-qm", "init"]);
    if let Some(text) = main {
        std::fs::write(fx.path("src/main.rs"), text).unwrap();
    }
    if let Some(text) = util {
        std::fs::write(fx.path("src/util.rs"), text).unwrap();
    }
    fx
}

/// `main()` gains a line, `hello()` gains a body and a public `extra()` is new.
fn edited() -> Fixture {
    repo_with(
        Some("mod util;\n\nfn main() {\n    util::hello();\n    util::extra();\n}\n"),
        Some("pub fn hello() {\n    let _greeting = 1;\n}\n\npub fn extra() {}\n"),
    )
}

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

/// The app on `fx` with the Changes panel on Local changes and the Structure
/// section open and read.
fn structure_of(fx: &Fixture) -> App {
    let mut app = app_with(fx);
    wait_for(&mut app, "git status", |a| a.app_state().changes.is_known());
    app.get_by_label("Changes").click();
    app.step();
    app.app_state_mut().structure.open = true;
    wait_for(&mut app, "the structure", |a| a.app_state().structure.diff().is_some());
    app
}

fn listed(app: &App) -> Vec<(String, ChangeState, usize, usize)> {
    app.app_state().structure.shown().into_iter().map(|c| (c.key.to_string(), c.state, c.added, c.removed)).collect()
}

#[test]
fn the_structure_lists_the_changed_scopes_of_the_working_tree_by_file() {
    let fx = edited();
    let mut app = structure_of(&fx);
    assert_eq!(
        listed(&app),
        [
            ("src/main.rs::main()".to_owned(), ChangeState::Modified, 1, 0),
            ("src/util.rs::hello()".to_owned(), ChangeState::Modified, 3, 1),
            ("src/util.rs::extra()".to_owned(), ChangeState::Added, 1, 0),
        ]
    );
    // The panel says it, by file, with the lines of each scope.
    app.get_by_label("3 changed scopes \u{b7} 2 files");
    app.get_by_label("src/main.rs (1)");
    app.get_by_label("src/util.rs (2)");
    app.get_by_label("modified src/main.rs::main() +1 -0");
    app.get_by_label("added src/util.rs::extra() +1 -0");

    // A row takes the canvas to the scope and shows it as it was before.
    app.get_by_label("modified src/util.rs::hello() +3 -1").click();
    app.settle_edges();
    assert_eq!(app.app_state().structure.selected.as_ref().map(|key| key.to_string()).as_deref(), Some("src/util.rs::hello()"));
    assert!(app.app_state().node_store.file_nodes.values().any(|node| node.path == fx.path("src/util.rs")), "its file is opened");
    app.get_by_label("BEFORE \u{b7} HEAD");
    app.get_by_label("\u{2212} pub fn hello() {}");
    // A scope that is new has no before.
    app.get_by_label("added src/util.rs::extra() +1 -0").click();
    app.settle_edges();
    app.get_by_label("This scope did not exist before.");
}

#[test]
fn a_change_of_white_space_alone_is_no_changed_scope_when_it_is_hidden() {
    // The same code, laid out differently.
    let fx = repo_with(Some("mod util;\n\nfn main()   {\n\n    util::hello( );\n}\n"), None);
    let mut app = structure_of(&fx);
    assert_eq!(listed(&app).len(), 1, "as written, main() differs");
    app.get_by_label("Hide whitespace").click();
    // The click is read in one frame and the comparison asked for in the next.
    app.step();
    app.step();
    wait_for(&mut app, "the structure again", |a| !a.app_state().structure.is_loading() && a.app_state().structure.diff().is_some());
    assert!(app.app_state().structure.ignore_whitespace);
    assert!(listed(&app).is_empty(), "with white space hidden nothing changed");
    app.get_by_label("0 changed scopes \u{b7} 0 files");
    app.get_by_label("No scope changed");
}

#[test]
fn the_kind_and_access_filters_keep_the_scopes_they_name() {
    // `main` only gains a line; `hello` becomes private: a signature change.
    let fx = repo_with(Some("mod util;\n\nfn main() {\n    util::hello();\n    util::hello();\n}\n"), Some("fn hello() {}\n\npub fn extra() {}\n"));
    let mut app = structure_of(&fx);
    let keys = |app: &App| -> Vec<String> { listed(app).into_iter().map(|c| c.0).collect() };
    assert_eq!(keys(&app), ["src/main.rs::main()", "src/util.rs::hello()", "src/util.rs::extra()"]);

    app.get_by_label("Signatures").click();
    app.run();
    assert_eq!(app.app_state().structure.kind, KindFilter::Signatures);
    assert_eq!(keys(&app), ["src/util.rs::hello()", "src/util.rs::extra()"], "a declaration changed, or the scope is new");
    app.get_by_label("2 of 3 with these filters");
    app.get_by_label("Structures").click();
    app.run();
    assert_eq!(keys(&app), ["src/main.rs::main()", "src/util.rs::extra()"], "a body changed, or the scope is new");

    app.get_by_label("All kinds").click();
    app.run();
    app.get_by_label("Public").click();
    app.run();
    assert_eq!(app.app_state().structure.access, AccessFilter::Public);
    assert_eq!(keys(&app), ["src/util.rs::extra()"]);
    app.get_by_label("Package-private").click();
    app.run();
    assert_eq!(keys(&app), ["src/main.rs::main()", "src/util.rs::hello()"]);
}

#[test]
fn story_traces_chain_the_changed_scopes_that_use_each_other() {
    let fx = edited();
    let mut app = structure_of(&fx);
    // Nothing is on the canvas: no relation is known.
    app.get_by_label("STORY TRACES (0)");
    app.open(&fx.path("src/main.rs"));
    app.open(&fx.path("src/util.rs"));
    app.settle_edges();
    for _ in 0..3 {
        app.step();
    }
    let trails = spatialcoding::ui::structure_panel::traces(app.app_state());
    let texts: Vec<(String, usize)> = trails.iter().map(|trail| (trail.text(), trail.steps.len())).collect();
    assert!(texts.contains(&("main() \u{2192} hello()".to_owned(), 2)) || texts.contains(&("main() \u{2192} extra()".to_owned(), 2)), "{texts:?}");
    assert!(texts.iter().all(|(_, steps)| *steps == 2), "main() uses the two changed functions of util.rs: {texts:?}");
    app.get_by_label(&format!("STORY TRACES ({})", trails.len()));
    assert!(app.query_all_by_label_contains("2 steps").next().is_some());

    // A story trace is read in the trace tray: its whole trail, at the last step.
    assert!(app.app_state().trace.is_none());
    let steps: Vec<String> = trails[0].steps.iter().map(|key| key.as_str().to_owned()).collect();
    app.get_by_label(&format!("Open in trace: {}", trails[0].text())).click();
    app.run();
    let trace = app.app_state().trace.as_ref().expect("the tray is open");
    let trail: Vec<String> = trace.frame().trail.iter().map(|step| step.key.as_str().to_owned()).collect();
    assert_eq!(trail, steps);
    assert_eq!(trace.primary().as_str(), steps[1]);
    let state = spatialcoding::trace::actions::describe(app.app_state());
    assert_eq!(state["call_site"]["index"], serde_json::json!(1), "the place where the first step uses the second");
}

#[test]
fn isolating_the_change_hides_and_veils_but_never_moves_a_node() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = edited();
    let mut app = structure_of(&fx);
    let main = app.open(&fx.path("src/main.rs"));
    let util = app.open(&fx.path("src/util.rs"));
    let other = app.open(&fx.path("web/a.ts"));
    app.settle_edges();
    app.app_state_mut().settings.canvas_mode = CanvasMode::Module;
    app.show_at(app.node_position(util), egui::Pos2::new(500.0, 200.0));
    let positions = |app: &App| {
        let mut all: Vec<_> = app.app_state().node_store.file_nodes.values().map(|n| (n.id, n.position)).collect();
        all.sort_by_key(|p| p.0);
        all
    };
    let start = positions(&app);
    let hidden = |app: &App| {
        let mut ids: Vec<u64> = app.app_state().node_store.view.hidden_files.iter().copied().collect();
        ids.sort();
        ids
    };
    let veil = spatialcoding::ui::tokens::tokens().bg2.gamma_multiply(spatialcoding::canvas::card_style::VEIL_ALPHA);
    let veils = |app: &App| frame_shapes(app).iter().filter(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.fill == veil)).count();
    assert!(hidden(&app).is_empty() && veils(&app) == 0);

    // With Context: the files that hold a changed scope, whole.
    app.get_by_label("With Context").click();
    app.run();
    assert_eq!(app.app_state().structure.isolate, Isolate::WithContext);
    assert_eq!(hidden(&app), [other], "the file nothing changed in is hidden");
    assert_eq!(veils(&app), 0, "the files that are kept are whole");
    assert_eq!(positions(&app), start);
    app.get_by_label_contains("isolated");

    // Exact: the same files, with what did not change veiled.
    app.get_by_label("Exact").click();
    app.run();
    assert_eq!(hidden(&app), [other]);
    assert_eq!(veils(&app), 0, "every card of main.rs and util.rs changed here");
    assert_eq!(positions(&app), start);

    // And back: With Context, then the whole map.
    app.get_by_label("With Context").click();
    app.run();
    assert_eq!(positions(&app), start);
    app.get_by_label("Stop isolating").click();
    app.run();
    assert_eq!(app.app_state().structure.isolate, Isolate::Off);
    assert!(hidden(&app).is_empty());
    assert_eq!(positions(&app), start, "nothing moved at any point");
    let _ = main;
}

#[test]
fn an_exact_isolation_veils_the_scopes_that_did_not_change() {
    use spatialcoding::canvas::semantic::CanvasMode;

    // Only `extra` is new; `hello` and `other` are as they were.
    let fx = repo_with(None, Some("pub fn hello() {}\n\npub fn extra() {}\n"));
    let mut app = structure_of(&fx);
    let util = app.open(&fx.path("src/util.rs"));
    app.settle_edges();
    app.app_state_mut().settings.canvas_mode = CanvasMode::Module;
    app.show_at(app.node_position(util), egui::Pos2::new(500.0, 200.0));
    let veil = spatialcoding::ui::tokens::tokens().bg2.gamma_multiply(spatialcoding::canvas::card_style::VEIL_ALPHA);
    let veils = |app: &App| frame_shapes(app).iter().filter(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.fill == veil)).count();
    // The changed card has a dot in the color of an added scope.
    let added = spatialcoding::ui::tokens::tokens().diff_add_hi;
    let dots = |app: &App| frame_shapes(app).iter().filter(|shape| matches!(shape, egui::Shape::Circle(circle) if circle.fill == added)).count();
    assert!(dots(&app) >= 1, "the new function has its dot");
    assert_eq!(veils(&app), 0);
    app.get_by_label("Exact").click();
    app.run();
    assert_eq!(veils(&app), 1, "hello() did not change and is veiled; extra() is not");
}

/// The comparison of the recording, in the panel: ripgrep at `9d738ad0`
/// against `71d71d2d`. The recording says "16 changed scopes · 5 files".
#[test]
#[ignore = "needs a checkout of ripgrep at 9d738ad0c009 in SPATIALCODING_FIXTURES"]
fn the_panel_reads_the_comparison_of_the_recording() {
    let fixtures = std::env::var_os("SPATIALCODING_FIXTURES").expect("SPATIALCODING_FIXTURES is not set");
    let root = std::fs::canonicalize(std::path::PathBuf::from(fixtures).join("ripgrep@9d738ad0c009")).unwrap();
    let rev = |short: &str| {
        let out = Command::new("git").arg("-C").arg(&root).args(["rev-parse", short]).output().unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let mut app = app();
    app.state_mut().open_folder(root.clone());
    wait_for(&mut app, "git status", |a| a.app_state().changes.is_known());
    app.get_by_label("Changes").click();
    app.step();
    {
        let state = app.app_state_mut();
        state.changes_view.source = spatialcoding::ui::changes_panel::ChangesSource::Range;
        state.changes_view.range_from = Some(rev("71d71d2d"));
        state.changes_view.range_to = Some(rev("9d738ad0c009"));
        state.structure.open = true;
    }
    wait_for(&mut app, "the structure", |a| a.app_state().structure.diff().is_some());

    // Fewer than the recording's 16 in 5, and the panel says why: only the
    // scopes whose own text changed are listed (no container that only holds
    // one), and three of the six changed files are not code.
    app.get_by_label("8 changed scopes \u{b7} 3 files");
    app.get_by_label("3 more changed files are not read as code");
    let choose = "modified crates/regex/src/literal.rs::impl TSeq::choose() +8 -3";
    app.get_by_label(choose).click();
    wait_for(&mut app, "the file", |a| !a.app_state().deps.is_waiting());
    app.get_by_label_contains("BEFORE \u{b7} 71d71d2d");
    app.get_by_label("\u{2212}         let (seq1, seq2) = (self, other);");
    assert_eq!(
        app.app_state().structure.selected.as_ref().map(|key| key.to_string()).as_deref(),
        Some("crates/regex/src/literal.rs::impl TSeq::choose()")
    );
}
