//! AI overlays: documents under `.spatial/docs` read over the map.
//! Their links name constructs; following one moves the canvas and leaves the
//! document open. Nothing they do changes the graph.

use egui_kittest::kittest::Queryable;
use spatialcoding::overlays::ConstructLink;
use spatialcoding::state::RightPanel;
use spatialcoding::ui::overlays_panel;

use crate::common::*;

const EXPLAIN: &str = "# How the demo starts\n\nIt begins in [main](spatialcoding://construct?path=src%2Fmain.rs%3A%3Amain), which calls [the helper](spatialcoding://construct?path=src%2Futil.rs%3A%3Ahello). There used to be [a logger](spatialcoding://construct?path=src%2Futil.rs%3A%3Alog).\n";

const WALKTHROUGH: &str = "---\nkind: walkthrough\ntitle: From main to hello\n---\n\n## Entry\nWhere the program starts.\n\n- `src/main.rs::main()`\n\n## Helpers\nWhat it calls.\n\n- `src/util.rs::hello()`\n- `src/util.rs`\n";

fn with_docs() -> (App, Fixture) {
    let fx = fixture();
    let write = |relative: &str, text: &str| {
        let path = fx.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(".spatial/docs/explain/how-the-demo-starts.md", EXPLAIN);
    write(
        ".spatial/docs/architecture/from-main-to-hello.md",
        WALKTHROUGH,
    );
    let mut app = app_with(&fx);
    app.app_state_mut().right_panel = Some(RightPanel::Overlays);
    app.run();
    (app, fx)
}

/// The edges as text, to compare the graph before and after.
fn graph(app: &App) -> Vec<String> {
    let state = app.app_state();
    let mut edges: Vec<String> = state
        .edge_store
        .all_edges()
        .map(|e| {
            format!(
                "{}>{} {:?} {:?} {:?}",
                e.source_node, e.target_node, e.source_span, e.target_span, e.relationship
            )
        })
        .collect();
    edges.sort();
    edges.push(format!("relations {}", state.relations.len()));
    edges
}

fn focus(app: &App) -> Option<String> {
    app.app_state()
        .overlays
        .focus
        .as_ref()
        .map(|key| key.to_string())
}

#[test]
fn the_panel_lists_the_documents_and_a_link_takes_the_canvas_to_its_construct() {
    let (mut app, fx) = with_docs();
    app.get_by_label("DOCUMENTS (2)");
    app.get_by_label_contains("Review guide: not found");
    assert_eq!(app.app_state().overlays.docs.len(), 2);

    // The explain opens in the reader, with its links.
    app.get_by_label("How the demo starts").click();
    app.run();
    assert_eq!(
        app.app_state().overlays.open.as_deref(),
        Some(".spatial/docs/explain/how-the-demo-starts.md")
    );
    assert!(
        app.app_state().node_store.file_nodes.is_empty(),
        "opening a document opens no file"
    );

    // A link names a construct: its file opens, the canvas goes there and
    // the document stays.
    app.get_by_label("the helper").click();
    app.settle_edges();
    assert_eq!(focus(&app).as_deref(), Some("src/util.rs::hello()"));
    assert_eq!(app.app_state().overlays.notice, None);
    assert!(app
        .app_state()
        .node_store
        .file_nodes
        .values()
        .any(|n| n.path == fx.path("src/util.rs")));
    assert!(
        app.app_state().overlays.open.is_some(),
        "the document is still open"
    );
    app.get_by_label("main").click();
    app.settle_edges();
    assert_eq!(focus(&app).as_deref(), Some("src/main.rs::main()"));

    // A construct that is not in this revision: a notice, and its file.
    app.get_by_label("a logger").click();
    app.settle_edges();
    assert_eq!(focus(&app).as_deref(), Some("src/util.rs"));
    app.get_by_label_contains("is not in this revision; showing its file");

    // The raw text of the document is one click away.
    app.get_by_label("Raw").click();
    app.run();
    assert!(app.app_state().overlays.raw);
    app.get_by_label_contains("spatialcoding://construct?path=src%2Fmain.rs%3A%3Amain");
}

#[test]
fn a_link_follows_its_construct_when_lines_are_added_above_it() {
    let (mut app, fx) = with_docs();
    let link = ConstructLink::parse(
        "spatialcoding://construct?path=src%2Fmain.rs%3A%3Amain&excerpt=util%3A%3Ahello",
    )
    .unwrap();
    overlays_panel::follow(app.app_state_mut(), &link);
    app.settle_edges();
    let line_of = |app: &App| app.app_state().lsp.target.map(|target| target.start_line);
    assert_eq!(focus(&app).as_deref(), Some("src/main.rs::main()"));
    assert_eq!(
        line_of(&app),
        Some(3),
        "the line of the excerpt, `util::hello();`"
    );

    // Three lines above the function: the same link, the same construct,
    // three lines further down.
    std::fs::write(
        fx.path("src/main.rs"),
        "// one\n// two\n// three\nmod util;\n\nfn main() {\n    util::hello();\n}\n",
    )
    .unwrap();
    let id = app
        .app_state()
        .node_store
        .file_nodes
        .values()
        .find(|n| n.path == fx.path("src/main.rs"))
        .unwrap()
        .id;
    let batch = spatialcoding::fs::watcher::WatchBatch {
        modified: vec![fx.path("src/main.rs")],
        ..Default::default()
    };
    spatialcoding::workspace::apply_fs_changes(app.app_state_mut(), &batch);
    app.settle_edges();
    assert_eq!(
        app.app_state().node_store.get_file(id).unwrap().line_count,
        8
    );
    overlays_panel::follow(app.app_state_mut(), &link);
    app.settle_edges();
    assert_eq!(focus(&app).as_deref(), Some("src/main.rs::main()"));
    assert_eq!(line_of(&app), Some(6));
}

/// The hull outlines drawn this frame: closed polygons in a hull color.
fn hulls(app: &App) -> usize {
    let colors = spatialcoding::ui::tokens::tokens().hulls;
    frame_shapes(app)
        .iter()
        .filter(|shape| matches!(shape, egui::Shape::Path(path) if path.closed && path.points.len() >= 3 && colors.contains(&path.stroke.color_mode_solid())))
        .count()
}

trait SolidColor {
    fn color_mode_solid(&self) -> egui::Color32;
}

impl SolidColor for egui::epaint::PathStroke {
    fn color_mode_solid(&self) -> egui::Color32 {
        match self.color {
            egui::epaint::ColorMode::Solid(color) => color,
            _ => egui::Color32::TRANSPARENT,
        }
    }
}

#[test]
fn a_walkthrough_shows_its_groups_and_a_chosen_group_gets_a_hull() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let (mut app, _fx) = with_docs();
    app.app_state_mut().settings.canvas_mode = CanvasMode::Module;
    app.get_by_label("From main to hello").click();
    app.run();
    app.get_by_label("2 groups \u{b7} 3 steps");
    app.get_by_label("Where the program starts.");
    assert_eq!(hulls(&app), 0, "no group is chosen yet");

    // Choosing a group opens its files, focuses its first construct and
    // draws its hull.
    app.get_by_label("Group Helpers").click();
    app.settle_edges();
    let overlay = &app.app_state().overlays;
    assert_eq!(overlay.group, Some(1));
    assert_eq!(
        overlay
            .hull_keys
            .iter()
            .map(|key| key.to_string())
            .collect::<Vec<_>>(),
        ["src/util.rs::hello()", "src/util.rs"]
    );
    assert_eq!(focus(&app).as_deref(), Some("src/util.rs::hello()"));
    assert_eq!(hulls(&app), 1);

    // Switching the document off takes its hull and its reader away; on
    // again brings them back.
    app.get_by_label("Show From main to hello").click();
    app.run();
    assert!(app.app_state().overlays.open_doc().is_none());
    assert_eq!(hulls(&app), 0);
    app.get_by_label("Show From main to hello").click();
    app.run();
    assert_eq!(hulls(&app), 1);
}

#[test]
fn removing_a_document_removes_its_overlay_and_the_graph_is_the_same_with_and_without_documents() {
    let (mut app, fx) = with_docs();
    // The two files on the canvas, and the graph they make.
    app.open(&fx.path("src/main.rs"));
    app.open(&fx.path("src/util.rs"));
    app.settle_edges();
    let before = graph(&app);
    assert!(before.len() > 1, "main.rs uses util.rs: {before:?}");

    // Everything a reader does: open, follow, choose a group.
    app.get_by_label("How the demo starts").click();
    app.run();
    app.get_by_label("the helper").click();
    app.settle_edges();
    app.get_by_label("From main to hello").click();
    app.run();
    app.get_by_label("Group Entry").click();
    app.settle_edges();
    assert_eq!(
        graph(&app),
        before,
        "the documents add no edge and no relation"
    );
    assert_eq!(app.app_state().overlays.hull_keys.len(), 1);

    // The file is deleted: the next reading of the folder drops the overlay.
    std::fs::remove_file(fx.path(".spatial/docs/architecture/from-main-to-hello.md")).unwrap();
    overlays_panel::refresh(app.app_state_mut(), 0.0, true);
    app.run();
    let overlay = &app.app_state().overlays;
    assert_eq!(overlay.docs.len(), 1);
    assert!(overlay.open.is_none() && overlay.group.is_none() && overlay.hull_keys.is_empty());
    assert_eq!(hulls(&app), 0);
    app.get_by_label("DOCUMENTS (1)");
    assert_eq!(graph(&app), before);

    // With the agents told to write review guides, the panel says so.
    std::fs::write(
        fx.path("AGENTS.md"),
        "## Review guide\n\nWrite `.spatial/docs/diffs/<slug>.md`.\n",
    )
    .unwrap();
    overlays_panel::refresh(app.app_state_mut(), 0.0, true);
    app.run();
    app.get_by_label("Review guide: in AGENTS.md");
}
