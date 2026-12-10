//! Layout panel: Auto Layout from the kebab, the Advanced Settings controls
//! and Reset Config.

use egui_kittest::kittest::Queryable;
use spatialcoding::layout::settings::{HAlign, LayoutSettings, SortMode, VAlign};
use spatialcoding::state::RightPanel;

use crate::common::*;

#[test]
fn auto_layout_places_importers_left_of_their_dependencies() {
    let fx = fixture();
    let mut app = app_with(&fx);
    assert!(
        app.app_state().layout_settings.auto_layout,
        "on by default, as in v2"
    );
    // Grid placement would put the second file to the right of the first.
    let util = app.open(&fx.path("src/util.rs"));
    let main = app.open(&fx.path("src/main.rs"));
    assert!(
        !app.app_state().layout_dirty,
        "laid out once the edges settled"
    );
    assert!(
        app.node_position(main).x < app.node_position(util).x,
        "main.rs uses util.rs, so it sits to its left"
    );
}

#[test]
fn disabling_auto_layout_from_the_kebab_keeps_new_files_where_they_open() {
    let fx = fixture();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    app.app_state_mut().right_panel = Some(RightPanel::Layout);
    app.run();
    app.get_by_label("Layout menu").click();
    app.run();
    app.get_by_label("Disable Auto Layout").click();
    app.run();
    assert!(!app.app_state().layout_settings.auto_layout);
    app.get_by_label_contains("Auto Layout is off");

    let util = app.open(&fx.path("src/util.rs"));
    let main = app.open(&fx.path("src/main.rs"));
    assert!(
        app.node_position(main).x > app.node_position(util).x,
        "without auto layout the grid order stays"
    );

    app.get_by_label("Layout menu").click();
    app.run();
    app.get_by_label("Enable Auto Layout").click();
    app.run();
    assert!(app.app_state().layout_settings.auto_layout);
}

#[test]
fn auto_layout_keeps_the_selected_file_still_on_screen() {
    let fx = fixture();
    let mut app = app_with(&fx);
    let util = app.open(&fx.path("src/util.rs"));
    app.app_state_mut().selection.select(util);
    let center = app.node_center(util);
    let before = app.app_state().viewport.world_to_screen(center);

    app.open(&fx.path("src/main.rs"));

    let after = app
        .app_state()
        .viewport
        .world_to_screen(app.node_center(util));
    assert_close(after, before);
}

#[test]
fn advanced_settings_controls_edit_the_layout_settings_and_reset_config_restores_them() {
    let mut app = app();
    app.app_state_mut().left_panel = None;
    app.app_state_mut().right_panel = Some(RightPanel::Layout);
    app.run();
    // Segments with labels shared by H and V Align ("Center") are distinct
    // widgets; click the unique ones.
    app.get_by_label("Left").click();
    app.run();
    app.get_by_label("Fill").click();
    app.run();
    app.get_by_label("Alt Rev").click();
    app.run();
    app.get_by_label("Break");
    {
        let s = &app.app_state().layout_settings;
        assert_eq!(s.h_align, HAlign::Left);
        assert_eq!(s.v_align, VAlign::Fill);
        assert_eq!(s.sort, SortMode::AltRev);
    }
    app.app_state_mut().layout_settings.auto_layout = false;
    app.app_state_mut().layout_settings.file_spacing = 42.0;

    app.run();
    app.get_by_label("Reset Config").click();
    app.run();

    let s = &app.app_state().layout_settings;
    let defaults = LayoutSettings::default();
    assert_eq!(
        (s.h_align, s.v_align, s.sort),
        (defaults.h_align, defaults.v_align, defaults.sort)
    );
    assert_eq!(s.file_spacing, 500.0);
    assert_eq!(
        (s.folder_spacing, s.folder_padding, s.rank_breaking),
        (500.0, 80.0, 6)
    );
    assert!(!s.auto_layout, "Reset Config keeps the Auto Layout toggle");
}

fn layout_panel_app(fx: &Fixture) -> App {
    let mut app = app_with(fx);
    app.app_state_mut().left_panel = None;
    app.app_state_mut().right_panel = Some(RightPanel::Layout);
    app.run();
    app
}

#[test]
fn the_barycenter_switch_is_off_by_default_and_reset_config_turns_it_off() {
    let fx = fixture();
    let mut app = layout_panel_app(&fx);
    assert!(
        !app.app_state().layout_settings.barycenter,
        "off by default"
    );

    app.get_by_label("Barycenter").click();
    app.run();
    assert!(app.app_state().layout_settings.barycenter);

    app.get_by_label("Reset Config").click();
    app.run();
    assert!(!app.app_state().layout_settings.barycenter);
}

#[test]
fn apply_layout_uses_the_canvas_node_size_and_keeps_the_selected_file_still() {
    let fx = fixture();
    let mut app = layout_panel_app(&fx);
    app.app_state_mut().layout_settings.auto_layout = false;
    app.app_state_mut().settings.node_width = 900.0;
    let util = app.open(&fx.path("src/util.rs"));
    let main = app.open(&fx.path("src/main.rs"));
    app.app_state_mut().selection.select(util);
    let before = app
        .app_state()
        .viewport
        .world_to_screen(app.node_center(util));

    app.get_by_label("Apply Layout").click();
    app.run();

    let s = app.app_state();
    let card_width = s
        .node_store
        .get_file(main)
        .unwrap()
        .world_rect(s.settings.node_width, s.settings.font_size)
        .width();
    assert_eq!(
        app.node_position(util).x - app.node_position(main).x,
        card_width + s.layout_settings.file_spacing,
        "the columns follow the measured card width, not the source width"
    );
    assert_close(s.viewport.world_to_screen(app.node_center(util)), before);
}

// ---- stable layout and pinned positions (TASK-109) ---------------------

use egui::{Modifiers, PointerButton, Pos2, Vec2};

/// `main.rs` and `util.rs` open at zoom 0.5, with the first one's center on
/// the canvas. Returns the app, the fixture and the two node ids.
fn two_files(persist: Option<&std::path::Path>) -> (App, Fixture, u64, u64) {
    let fx = fixture();
    let mut app = app();
    if let Some(settings) = persist {
        app.state_mut()
            .enable_settings_persistence(settings.to_owned());
    }
    app.state_mut().open_folder(fx.root.clone());
    app.run();
    let a = app.open(&fx.path("src/main.rs"));
    let b = app.open(&fx.path("src/util.rs"));
    {
        let vp = &mut app.app_state_mut().viewport;
        vp.zoom = 0.5;
        vp.target_zoom = 0.5;
    }
    let center = app.node_center(a);
    app.show_at(center, CANVAS_SPOT);
    (app, fx, a, b)
}

fn drag_node(app: &mut App, id: u64, by: Vec2) {
    let from = app
        .app_state()
        .viewport
        .world_to_screen(app.node_center(id));
    click_at(app, from, Modifiers::NONE);
    drag(app, from, from + by);
}

#[test]
fn a_dragged_file_keeps_its_place_when_other_files_open_and_a_reset_gives_it_back() {
    let (mut app, fx, a, _b) = two_files(None);
    let laid_out = app.node_position(a);
    drag_node(&mut app, a, Vec2::new(120.0, 90.0));
    let dropped = app.node_position(a);
    assert_ne!(dropped, laid_out);
    assert!(app.app_state().node_store.get_file(a).unwrap().pinned);

    // Opening another file asks for a layout; the file stays where it was dropped.
    app.open(&fx.path("web/a.ts"));
    app.settle_edges();
    app.run();
    assert_eq!(
        app.node_position(a),
        dropped,
        "the layout puts a pinned file back"
    );

    // The command forgets the position and lays out again.
    let command = spatialcoding::commands::find("layout:resetPositions").unwrap();
    let forgotten = (command.run)(app.app_state_mut(), &serde_json::json!({})).unwrap();
    app.run();
    assert_eq!(forgotten["forgotten"], 1, "the one file dragged");
    assert!(!app.app_state().node_store.get_file(a).unwrap().pinned);
    assert_ne!(app.node_position(a), dropped, "laid out again");
}

#[test]
fn one_file_can_be_unpinned_without_forgetting_the_others() {
    let (mut app, _fx, a, b) = two_files(None);
    let (a_laid_out, b_laid_out) = (app.node_position(a), app.node_position(b));
    drag_node(&mut app, a, Vec2::new(120.0, 90.0));
    drag_node(&mut app, b, Vec2::new(-60.0, 140.0));
    let b_dropped = app.node_position(b);
    assert_eq!(app.app_state().pins.len(), 2);

    // Unpin only the first: select it and run the command.
    app.app_state_mut().selection.select(a);
    let command = spatialcoding::commands::find("layout:unpinSelected").unwrap();
    let answer = (command.run)(app.app_state_mut(), &serde_json::json!({})).unwrap();
    app.run();
    assert_eq!(answer["unpinned"], 1);
    assert_eq!(app.app_state().pins.len(), 1, "the other pin is kept");
    assert!(!app.app_state().node_store.get_file(a).unwrap().pinned);
    assert!(app.app_state().node_store.get_file(b).unwrap().pinned);
    assert_eq!(
        app.node_position(b),
        b_dropped,
        "the file still pinned stays where it was dropped"
    );
    assert_ne!(
        app.node_position(a),
        a_laid_out + Vec2::new(240.0, 180.0),
        "the unpinned one is laid out again"
    );
    let _ = b_laid_out;

    // Nothing selected that is pinned: nothing happens.
    let again = (command.run)(app.app_state_mut(), &serde_json::json!({})).unwrap();
    assert_eq!(again["unpinned"], 0);
}

#[test]
fn the_session_follows_the_canvas_even_when_settings_are_not_kept() {
    let (mut app, _fx, _a, _b) = two_files(None);
    for _ in 0..8 {
        app.step();
    }
    let session = app.app_state().pins.session().cloned();
    assert_eq!(
        session.map(|s| s.open),
        Some(vec!["src/main.rs".to_owned(), "src/util.rs".to_owned()]),
        "the session is taken about once a second without settings persistence"
    );
}

#[test]
fn the_open_files_the_camera_and_the_level_come_back_with_the_project() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let (mut first, fx, _a, _b) = two_files(Some(&settings));
    {
        let state = first.app_state_mut();
        state.settings.canvas_mode = CanvasMode::Module;
        state.viewport.zoom = 0.65;
        state.viewport.target_zoom = 0.65;
        state.viewport.offset = Vec2::new(123.0, -45.0);
    }
    // The session is written with the pins, about once a second.
    for _ in 0..8 {
        first.step();
    }
    let file =
        spatialcoding::layout::pins::PinStore::file_for(&dir.path().join("layouts"), &fx.root);
    let written = std::fs::read_to_string(&file).expect("the session is written");
    assert!(
        written.contains("\"src/main.rs\"") && written.contains("\"module\""),
        "{written}"
    );
    drop(first);

    // The project again: the two files are open, the camera and level are back.
    let open_of = |app: &App| -> Vec<String> {
        let mut names: Vec<String> = app
            .app_state()
            .node_store
            .file_nodes
            .values()
            .map(|n| n.file_name().to_owned())
            .collect();
        names.sort();
        names
    };
    let mut second = app();
    second
        .state_mut()
        .enable_settings_persistence(settings.clone());
    second.state_mut().open_folder(fx.root.clone());
    second.settle_edges();
    assert_eq!(open_of(&second), ["main.rs", "util.rs"]);
    let state = second.app_state();
    assert_eq!(state.canvas_mode(), CanvasMode::Module);
    assert_eq!(
        (state.viewport.zoom, state.viewport.offset),
        (0.65, Vec2::new(123.0, -45.0))
    );
    drop(second);

    // With Restore Session off the project opens empty and the session is kept.
    let mut third = app();
    third
        .state_mut()
        .enable_settings_persistence(settings.clone());
    third.app_state_mut().settings.restore_session = false;
    third.state_mut().open_folder(fx.root.clone());
    third.run();
    assert!(open_of(&third).is_empty());
    for _ in 0..8 {
        third.step();
    }
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("\"src/main.rs\""),
        "not overwritten while the setting is off"
    );

    // Another project has no session of this one.
    let other = fixture();
    let mut fourth = app();
    fourth.state_mut().enable_settings_persistence(settings);
    fourth.state_mut().open_folder(other.root.clone());
    fourth.run();
    assert!(open_of(&fourth).is_empty());
}

#[test]
fn pinned_positions_come_back_when_the_app_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    let (mut first, fx, a, b) = two_files(Some(&settings));
    drag_node(&mut first, a, Vec2::new(200.0, -60.0));
    let (a_at, b_at) = (first.node_position(a), first.node_position(b));
    assert_eq!(
        first.app_state().pins.len(),
        1,
        "only the dragged file is pinned"
    );
    // The pins are written about once a second.
    for _ in 0..8 {
        first.step();
    }
    let file =
        spatialcoding::layout::pins::PinStore::file_for(&dir.path().join("layouts"), &fx.root);
    assert!(file.exists(), "{} written", file.display());
    drop(first);

    let mut second = app();
    second
        .state_mut()
        .enable_settings_persistence(settings.clone());
    second.state_mut().open_folder(fx.root.clone());
    // The session brings the two files back: wait for their edges.
    second.settle_edges();
    let a2 = second.open(&fx.path("src/main.rs"));
    let b2 = second.open(&fx.path("src/util.rs"));
    second.settle_edges();
    second.run();
    assert_eq!(
        second.node_position(a2),
        a_at,
        "main.rs is where it was left"
    );
    assert_ne!(second.node_position(b2), a_at);
    assert_eq!(
        second.node_position(b2),
        b_at,
        "util.rs is laid out around it the same way"
    );

    // Another project does not see them.
    let other = fixture();
    let mut third = app();
    third.state_mut().enable_settings_persistence(settings);
    third.state_mut().open_folder(other.root.clone());
    third.run();
    assert!(third.app_state().pins.is_empty());

    // Resetting writes the empty set down.
    let command = spatialcoding::commands::find("layout:resetPositions").unwrap();
    assert_eq!(
        (command.run)(second.app_state_mut(), &serde_json::json!({})).unwrap()["forgotten"],
        1
    );
    for _ in 0..8 {
        second.step();
    }
    assert!(spatialcoding::layout::pins::PinStore::for_root(
        &fx.root,
        Some(dir.path().join("layouts"))
    )
    .is_empty());
}

#[test]
fn dragging_a_folder_pins_every_file_in_it_and_undo_lets_go() {
    use spatialcoding::undo::Snapshot;

    let (mut app, fx, a, b) = two_files(None);
    let before = Snapshot::capture(app.app_state());
    let folder = app.app_state().node_store.file_folder(a).unwrap();
    {
        let state = app.app_state_mut();
        state
            .node_store
            .translate_node(folder, Vec2::new(40.0, 40.0));
        spatialcoding::workspace::pin_moved(state, folder);
    }
    assert!(
        app.app_state().node_store.get_file(a).unwrap().pinned
            && app.app_state().node_store.get_file(b).unwrap().pinned
    );
    let pinned = Snapshot::capture(app.app_state());
    assert_ne!(before, pinned, "a pin is a change the history sees");
    before.apply(app.app_state_mut());
    assert!(
        !app.app_state().node_store.get_file(a).unwrap().pinned,
        "undo takes the pin away"
    );
    pinned.apply(app.app_state_mut());
    assert!(
        app.app_state().node_store.get_file(a).unwrap().pinned,
        "redo puts it back"
    );
    let _ = fx;
}

#[test]
fn the_same_files_opened_in_another_order_are_laid_out_the_same() {
    let positions = |order: [&str; 4]| {
        let fx = fixture();
        let mut app = app_with(&fx);
        for path in order {
            app.open(&fx.path(path));
        }
        app.settle_edges();
        app.run();
        let state = app.app_state();
        let mut by_path: Vec<(String, (f32, f32))> = state
            .node_store
            .file_nodes
            .values()
            .map(|n| {
                (
                    n.path.strip_prefix(&fx.root).unwrap().display().to_string(),
                    (n.position.x, n.position.y),
                )
            })
            .collect();
        by_path.sort_by(|x, y| x.0.cmp(&y.0));
        by_path
    };
    let forward = positions(["src/main.rs", "src/util.rs", "web/app.ts", "web/a.ts"]);
    assert_eq!(
        forward,
        positions(["src/main.rs", "src/util.rs", "web/app.ts", "web/a.ts"]),
        "the same order twice"
    );
    let backward = positions(["web/a.ts", "web/app.ts", "src/util.rs", "src/main.rs"]);
    let mixed = positions(["web/app.ts", "src/main.rs", "web/a.ts", "src/util.rs"]);
    assert_eq!(forward.len(), 4);
    assert_eq!(forward, backward);
    assert_eq!(forward, mixed);
}

#[test]
fn panning_zooming_and_changing_level_inside_a_shape_never_move_a_node() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let (mut app, _fx, a, b) = two_files(None);
    let positions = |app: &App| {
        let s = app.app_state();
        let mut all: Vec<_> = s
            .node_store
            .file_nodes
            .values()
            .map(|n| (n.id, n.position))
            .collect();
        all.sort_by_key(|p| p.0);
        all
    };
    let start = positions(&app);
    let spot = CANVAS_SPOT;
    // The wheel pans, Ctrl+wheel zooms, right-drag and Space+drag pan.
    wheel(&mut app, spot, Vec2::new(40.0, 25.0), Modifiers::NONE);
    wheel(&mut app, spot, Vec2::new(0.0, 120.0), Modifiers::CTRL);
    drag_with(
        &mut app,
        PointerButton::Secondary,
        spot,
        spot + Vec2::new(150.0, -80.0),
    );
    hold_key(&mut app, egui::Key::Space, true);
    drag(&mut app, spot, spot + Vec2::new(-90.0, 60.0));
    hold_key(&mut app, egui::Key::Space, false);
    assert_eq!(
        positions(&app),
        start,
        "the camera moved, the nodes did not"
    );
    // Starting in Code (cards), moving to Architecture changes shape and
    // relayouts the source; Package shares that source layout.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Architecture, None);
    app.run();
    let source = positions(&app);
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Package, None);
    app.run();
    assert_eq!(
        positions(&app),
        source,
        "Architecture and Package share one layout"
    );
    // Module and Code draw them as their cards: they are laid out at that
    // size, the same at both, and never over one another.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    let cards = positions(&app);
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Code, None);
    app.run();
    assert_eq!(positions(&app), cards, "Module and Code share one layout");
    {
        let s = app.app_state();
        let (ra, rb) = [a, b]
            .map(|id| {
                s.node_store
                    .get_file(id)
                    .unwrap()
                    .world_rect(s.settings.node_width, s.settings.font_size)
            })
            .into();
        assert!(!ra.intersects(rb), "{ra:?} {rb:?}");
    }
    // Back to a source-shaped level: every file is where it was.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Package, None);
    app.run();
    assert_eq!(
        positions(&app),
        source,
        "Package returns to its source layout"
    );
    let _ = Pos2::ZERO;
}
