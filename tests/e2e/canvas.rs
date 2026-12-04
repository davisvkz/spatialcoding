use egui::{Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::kittest::Queryable;

use crate::common::*;

#[test]
fn semantic_canvas_level_buttons_zoom_around_the_canvas_center() {
    let fx = fixture();
    let path = fx.path("src/scopes.ts");
    std::fs::write(
        &path,
        "class Counter {\n    read() {\n        const value = 7;\n        return value;\n    }\n    reset() {\n        this.value = 0;\n    }\n}\n",
    )
    .unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&path);
    let pos = app.node_position(id);
    app.show_at(pos, Pos2::new(400.0, 300.0));
    let texts = |app: &App| {
        frame_shapes(app)
            .into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let center = app.app_state().canvas_rect.center();
    assert!(texts(&app).iter().any(|s| s.trim() == "return"));

    // The relations of a level are worked out on a worker that asks for
    // repaints: wait for them before running to rest.
    app.get_by_label("Semantic blocks").click();
    app.settle_relations();
    app.run();
    app.get_by_label("Architecture").click();
    app.settle_relations();
    app.run();
    // Architecture: the folder is a card and the file is a ghost with its name.
    assert!(texts(&app).iter().any(|s| s == "scopes.ts"), "the file's ghost is labelled");
    // The folder is titled inside its box: its name, what it is and its file count.
    let architecture = texts(&app);
    assert!(architecture.iter().any(|s| s == "directory"), "{architecture:?}");
    assert!(architecture.iter().any(|s| s == "1 file"), "{architecture:?}");
    assert!(!texts(&app).iter().any(|s| s.contains("Counter")));
    app.get_by_label("Package").click();
    app.settle_relations();
    app.run();
    // Package: the file is a card titled with its name and the word `file`,
    // and its constructs are ghosts with no text.
    let package = texts(&app);
    assert!(package.iter().any(|s| s == "scopes.ts"));
    assert!(package.iter().any(|s| s == "file"), "the file card says what it is: {package:?}");
    assert!(!package.iter().any(|s| s == "Counter" || s == "CLASS" || s == "read"), "a ghost has no name: {package:?}");
    app.get_by_label("Module").click();
    app.settle_relations();
    app.run();
    let module = texts(&app);
    // A card shows the name and, apart, the kind in capitals.
    assert!(module.iter().any(|s| s == "Counter"));
    assert!(module.iter().any(|s| s == "CLASS"));
    assert!(module.iter().any(|s| s == "read"));
    assert!(module.iter().any(|s| s == "METHOD"));
    assert!(!module.iter().any(|s| s.contains("value;")));
    assert!(app.app_state().viewport.zoom < 1.0);
    // Module draws the file as its cards: the file is laid out again at that size.
    {
        let state = app.app_state();
        let node = state.node_store.get_file(id).unwrap();
        let cards = node.cards().expect("the file is drawn as its cards");
        assert_eq!(node.world_rect(state.settings.node_width, state.settings.font_size).width(), cards.x);
    }

    let method = painted_token_rect(&app, "read", app.app_state().canvas_rect);
    let sibling = painted_token_rect(&app, "reset", app.app_state().canvas_rect);
    assert!((method.left() - sibling.left()).abs() < 1.0, "the methods of a class are stacked: {method:?} {sibling:?}");
    assert!(method.top() < sibling.top());
    click_at_stepping(&mut app, method.center(), Modifiers::NONE);
    let selected = &app.app_state().selection.symbols()[0];
    assert_eq!(
        (selected.node_id, selected.span.start, selected.span.end),
        (id, 1, 4)
    );

    // The selected card, on the screen.
    let selected_at = |app: &App| app.state().card_on_screen(id, 1).expect("the card of `read`").left_top();
    let selected_before = selected_at(&app);
    // The click on the method asked a language server about it: its answer
    // and its toast ask for repaints, so the frames are stepped, not run to
    // rest (under load `run()` gave up here now and then).
    let rest = |app: &mut App| {
        app.settle_relations();
        for _ in 0..6 {
            app.step();
        }
    };
    app.get_by_label("Code").click();
    rest(&mut app);
    assert!(
        (selected_at(&app) - selected_before).length() < 0.5,
        "the selected method stays where it is on screen when the level changes"
    );
    assert!(texts(&app).iter().any(|s| s.trim() == "return"));
    let read_code = painted_token_rect(&app, "return", app.app_state().canvas_rect);
    let reset_code = painted_token_rect(&app, "this", app.app_state().canvas_rect);
    assert!(read_code.bottom() < reset_code.top(), "the two code bodies belong to cards one under the other");
    let reset_name = painted_token_rect(&app, "reset", app.app_state().canvas_rect);
    click_at_stepping(&mut app, reset_name.center(), Modifiers::NONE);
    assert_eq!(app.app_state().selection.symbols()[0].span.start, 5);

    app.app_state_mut().settings.lsp.smooth_transition = false;
    spatialcoding::workspace::focus_location(app.app_state_mut(), &path, 6);
    app.settle_edges();
    let landed = painted_token_rect(&app, "this", app.app_state().canvas_rect);
    assert!(
        (landed.center().y - center.y).abs() < 4.0,
        "jump targets the projected code row"
    );
    app.get_by_label("Semantic blocks").click();
    rest(&mut app);
    assert!(app.query_by_label("Architecture").is_none());
    assert!(texts(&app).iter().any(|s| s.trim() == "return"));
}

#[test]
fn semantic_canvas_wheel_zoom_changes_the_size_not_the_level() {
    let fx = fixture();
    let mut app = app_with(&fx);
    app.open(&fx.path("src/main.rs"));
    app.show_at(Pos2::ZERO, CANVAS_SPOT);
    app.app_state_mut().settings.smooth_zoom = false;
    app.get_by_label("Semantic blocks").click();
    app.run();
    app.get_by_label("Module").click();
    app.run();
    let modifiers = Modifiers::CTRL;
    let focus = app.app_state().viewport.screen_to_world(CANVAS_SPOT);
    for target in [0.50_f32, 0.15, 0.06, 0.16, 0.45, 0.90] {
        let old_zoom = app.app_state().viewport.zoom;
        let delta = (target / old_zoom).ln() / 0.005;
        wheel(&mut app, CANVAS_SPOT, Vec2::new(0.0, delta), modifiers);
        let zoom = app.app_state().viewport.zoom;
        assert!((zoom - target).abs() < 0.001, "expected {target}, got {zoom}");
        assert!((app.app_state().viewport.screen_to_world(CANVAS_SPOT) - focus).length() < 0.01);
        assert!(
            app.get_by_label("Module")
                .toggled()
                .is_some_and(|s| s == egui::accesskit::Toggled::True),
            "zoom {zoom} must not change the level"
        );
        assert_eq!(app.app_state().canvas_mode(), spatialcoding::canvas::semantic::CanvasMode::Module);
    }
}

#[test]
fn semantic_canvas_double_click_drills_in_without_losing_the_pointer_anchor() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let mut app = app_with_stepping(&fx, 1.0 / 60.0);
    let id = app.open(&fx.path("src/main.rs"));
    let at = app.node_center(id);
    {
        let state = app.app_state_mut();
        state.settings.canvas_mode = CanvasMode::Package;
        state.viewport.zoom = 0.20;
        state.viewport.target_zoom = 0.20;
    }
    app.show_at(at, CANVAS_SPOT);
    assert_eq!(app.app_state().canvas_mode(), CanvasMode::Package);
    double_click_at(&mut app, CANVAS_SPOT);
    assert_eq!(app.app_state().canvas_mode(), CanvasMode::Module);
    // Module lays the file out as its cards: what was under the pointer
    // starts at the pointer, so the file is still there.
    let state = app.app_state();
    let file = state.node_store.get_file(id).unwrap().world_rect(state.settings.node_width, state.settings.font_size);
    assert!(state.viewport.world_to_screen_rect(file).contains(CANVAS_SPOT + Vec2::splat(2.0)), "{file:?}");
    let _ = at;
}

/// Two nodes side by side at zoom 0.5, `a` centered on `CANVAS_SPOT`.
/// Returns (app, a, b, screen center of a, screen center of b).
fn two_nodes() -> (App, Fixture, u64, u64, Pos2, Pos2) {
    two_nodes_stepping(DEFAULT_STEP_DT)
}

fn two_nodes_stepping(step_dt: f32) -> (App, Fixture, u64, u64, Pos2, Pos2) {
    let fx = fixture();
    let mut app = app_with_stepping(&fx, step_dt);
    let a = app.open(&fx.path("src/main.rs"));
    let b = app.open(&fx.path("src/util.rs"));
    {
        let vp = &mut app.app_state_mut().viewport;
        vp.zoom = 0.5;
        vp.target_zoom = 0.5;
    }
    let a_center = app.node_center(a);
    app.show_at(a_center, CANVAS_SPOT);
    let vp = &app.app_state().viewport;
    let (sa, sb) = (
        vp.world_to_screen(app.node_center(a)),
        vp.world_to_screen(app.node_center(b)),
    );
    (app, fx, a, b, sa, sb)
}

#[test]
fn click_selects_shift_click_toggles_and_empty_click_clears() {
    let (mut app, _fx, a, b, sa, sb) = two_nodes();

    click_at(&mut app, sa, Modifiers::NONE);
    assert_eq!(app.selected(), [a]);
    assert_eq!(app.app_state().selection.primary, Some(a));

    click_at(&mut app, sb, Modifiers::SHIFT);
    assert_eq!(app.selected(), [a, b]);
    assert_eq!(app.app_state().selection.primary, Some(b));

    click_at(&mut app, sa, Modifiers::SHIFT);
    assert_eq!(app.selected(), [b]);

    click_at(&mut app, sa, Modifiers::NONE);
    assert_eq!(app.selected(), [a], "plain click replaces the selection");

    click_at(&mut app, Pos2::new(750.0, 800.0), Modifiers::NONE);
    assert!(app.selected().is_empty());
}

#[test]
fn dragging_moves_the_selected_node_in_world_units() {
    let (mut app, _fx, a, b, sa, _) = two_nodes();
    click_at(&mut app, sa, Modifiers::NONE);
    let before = app.node_position(a);
    let other_before = app.node_position(b);

    drag(&mut app, sa, sa + Vec2::new(100.0, 50.0));

    let moved = app.node_position(a) - before;
    // Screen delta / zoom 0.5; egui may swallow the first few pixels before the drag starts.
    assert!(
        moved.x > 150.0 && moved.x <= 200.0 + 1e-3,
        "moved {moved:?}"
    );
    assert!(moved.y > 75.0 && moved.y <= 100.0 + 1e-3, "moved {moved:?}");
    assert_eq!(
        app.node_position(b),
        other_before,
        "unselected node stays put"
    );
}

#[test]
fn right_drag_pans_without_moving_the_selected_node() {
    let (mut app, _fx, a, _, sa, _) = two_nodes();
    click_at(&mut app, sa, Modifiers::NONE);
    let (node_before, offset_before) = (app.node_position(a), app.app_state().viewport.offset);

    drag_with(
        &mut app,
        PointerButton::Secondary,
        sa,
        sa + Vec2::new(100.0, 50.0),
    );

    assert_ne!(
        app.app_state().viewport.offset,
        offset_before,
        "view panned"
    );
    assert_eq!(app.node_position(a), node_before, "selected node stays put");
}

#[test]
fn space_drag_pans_without_moving_the_selected_node() {
    let (mut app, _fx, a, _, sa, _) = two_nodes();
    click_at(&mut app, sa, Modifiers::NONE);
    let (node_before, offset_before) = (app.node_position(a), app.app_state().viewport.offset);

    hold_key(&mut app, Key::Space, true);
    drag(&mut app, sa, sa + Vec2::new(100.0, 50.0));
    hold_key(&mut app, Key::Space, false);

    assert_ne!(
        app.app_state().viewport.offset,
        offset_before,
        "view panned"
    );
    assert_eq!(app.node_position(a), node_before, "selected node stays put");
}

#[test]
fn ctrl_wheel_zooms_around_the_cursor() {
    let (mut app, _fx, _, _, _, _) = two_nodes();
    let anchor = app.app_state().viewport.screen_to_world(CANVAS_SPOT);

    wheel(
        &mut app,
        CANVAS_SPOT,
        Vec2::new(0.0, 100.0),
        Modifiers::CTRL,
    );

    let vp = &app.app_state().viewport;
    assert!(vp.zoom > 0.5, "zoomed in: {}", vp.zoom);
    assert_close(vp.screen_to_world(CANVAS_SPOT), anchor);

    wheel(
        &mut app,
        CANVAS_SPOT,
        Vec2::new(0.0, -400.0),
        Modifiers::CTRL,
    );
    assert!(app.app_state().viewport.zoom < 0.5, "zoomed out");
}

#[test]
fn smooth_zoom_animates_over_frames_keeping_the_cursor_anchored() {
    let (mut app, ..) = two_nodes_stepping(1.0 / 60.0);
    assert!(app.app_state().settings.smooth_zoom, "on by default");
    let anchor = app.app_state().viewport.screen_to_world(CANVAS_SPOT);

    wheel_frame(
        &mut app,
        CANVAS_SPOT,
        Vec2::new(0.0, 100.0),
        Modifiers::CTRL,
    );

    let (first, target) = {
        let vp = &app.app_state().viewport;
        (vp.zoom, vp.target_zoom)
    };
    assert!(target > 0.5, "target zoomed in: {target}");
    assert!(
        first > 0.5 && first < target,
        "first frame is part way: {first} of {target}"
    );
    assert!(wants_repaint(&app), "keeps repainting while animating");
    assert_close(
        app.app_state().viewport.screen_to_world(CANVAS_SPOT),
        anchor,
    );

    let mut prev = first;
    for frame in 0..120 {
        app.step();
        let vp = &app.app_state().viewport;
        assert!(
            vp.zoom >= prev,
            "frame {frame}: zoom went back {prev} -> {}",
            vp.zoom
        );
        assert_close(vp.screen_to_world(CANVAS_SPOT), anchor);
        prev = vp.zoom;
    }
    let vp = &app.app_state().viewport;
    assert_eq!(vp.zoom, target);
    assert!(vp.zoom_center.is_none(), "animation finished");
}

#[test]
fn without_smooth_zoom_the_zoom_applies_at_once() {
    let (mut app, ..) = two_nodes_stepping(1.0 / 60.0);
    app.app_state_mut().settings.smooth_zoom = false;
    let anchor = app.app_state().viewport.screen_to_world(CANVAS_SPOT);

    wheel_frame(
        &mut app,
        CANVAS_SPOT,
        Vec2::new(0.0, 100.0),
        Modifiers::CTRL,
    );

    let vp = &app.app_state().viewport;
    assert!(vp.zoom > 0.5);
    assert_eq!(vp.zoom, vp.target_zoom, "no animation");
    assert_close(vp.screen_to_world(CANVAS_SPOT), anchor);
}

#[test]
fn plain_wheel_pans() {
    let (mut app, _fx, _, _, _, _) = two_nodes();
    let before = app.app_state().viewport.offset;

    wheel(
        &mut app,
        CANVAS_SPOT,
        Vec2::new(0.0, -40.0),
        Modifiers::NONE,
    );

    let vp = &app.app_state().viewport;
    assert_eq!(vp.zoom, 0.5, "no zoom without Ctrl");
    assert!(
        vp.offset.y < before.y,
        "panned: {:?} -> {:?}",
        before,
        vp.offset
    );
    assert_eq!(vp.offset.x, before.x);
}

#[test]
fn shift_f_fits_every_node_on_screen() {
    let (mut app, _fx, a, b, _, _) = two_nodes();
    app.show_at(Pos2::new(50_000.0, 50_000.0), CANVAS_SPOT);

    app.press_key_modifiers(Modifiers::SHIFT, egui::Key::F);
    app.run();

    let s = app.app_state();
    let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 900.0));
    let visible = s.viewport.visible_world_rect(screen);
    for id in [a, b] {
        let rect = s
            .node_store
            .get_file(id)
            .unwrap()
            .world_rect(s.settings.node_width, s.settings.font_size);
        assert!(visible.contains_rect(rect), "node {id} off screen");
    }
}

#[test]
fn f_centers_the_view_on_the_point_under_the_mouse() {
    let (mut app, _fx, _, _, _, _) = two_nodes();
    let mouse = Pos2::new(1000.0, 300.0);
    let target = app.app_state().viewport.screen_to_world(mouse);
    app.input_mut()
        .events
        .push(egui::Event::PointerMoved(mouse));
    app.step();

    app.press_key(egui::Key::F);
    app.run();

    // The point under the mouse lands at the middle of the canvas, which
    // excludes the side panels.
    let center = app.app_state().canvas_rect.center();
    assert_close(app.app_state().viewport.world_to_screen(target), center);
}

#[test]
fn escape_clears_the_selection() {
    let (mut app, _fx, a, _, sa, _) = two_nodes();
    click_at(&mut app, sa, Modifiers::NONE);
    assert_eq!(app.selected(), [a]);

    app.press_key(egui::Key::Escape);
    app.run();
    assert!(app.selected().is_empty());
}

/// Every shape of the last frame, with nested `Shape::Vec`s flattened.
/// Strongest alpha among bezier edges whose stroke is blue-dominant.
fn max_bezier_alpha(shapes: &[egui::Shape]) -> u8 {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::CubicBezier(b) => match b.stroke.color {
                egui::epaint::ColorMode::Solid(c) => {
                    let [r, g, bl, a] = c.to_srgba_unmultiplied();
                    (bl > r && bl >= g).then_some(a)
                }
                _ => None,
            },
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn selecting_a_node_lifts_its_edges_without_adding_symbol_badges() {
    let fx = fixture();
    let mut app = app_with(&fx);
    let main = app.open(&fx.path("src/main.rs"));
    let util = app.open(&fx.path("src/util.rs"));
    assert_eq!(
        app.app_state().edge_store.all_edges().count(),
        2,
        "main imports util and references util::hello"
    );
    {
        let s = app.app_state_mut();
        s.node_store.get_file_mut(main).unwrap().position = Pos2::new(0.0, 0.0);
        s.node_store.get_file_mut(util).unwrap().position = Pos2::new(900.0, 0.0);
        s.viewport.zoom = 0.6;
        s.viewport.target_zoom = 0.6;
        s.right_panel = None;
        // Alphas are read from solid strokes; the default gradient paints
        // per-vertex colors instead.
        s.edge_style.use_gradient = false;
    }
    app.show_at(Pos2::new(800.0, 60.0), Pos2::new(700.0, 300.0));

    let idle = frame_shapes(&app);
    let idle_alpha = max_bezier_alpha(&idle);
    // Depth opacity: both files share `src/`, so the idle edge is fully
    // opaque (folder distance 0). Far-apart folders fade (geometry tests).
    assert_eq!(idle_alpha, 255, "same-folder idle edge");

    app.app_state_mut().selection.select(main);
    app.run();
    let selected = frame_shapes(&app);
    assert!(
        max_bezier_alpha(&selected) > 200,
        "the selection's edge is opaque light blue"
    );
    assert_eq!(
        texts_equal(&selected, "hello") - texts_equal(&idle, "hello"),
        0,
        "selection must not add blue symbol-name badges"
    );
}

/// The font of code on the canvas: the design's monospace at the levels,
/// egui's own under its name at Classic.
fn is_code_family(family: &egui::FontFamily) -> bool {
    *family == egui::FontFamily::Monospace
        || *family == egui::FontFamily::Name(spatialcoding::canvas::look::CLASSIC_CODE_FAMILY.into())
}

fn painted_token_rect(app: &App, token: &str, within: egui::Rect) -> egui::Rect {
    let found = |code_only: bool| {
        frame_shapes(app).iter().find_map(|shape| {
            let egui::Shape::Text(text) = shape else {
                return None;
            };
            let mono = text.galley.job.sections.first().is_some_and(|s| is_code_family(&s.format.font_id.family));
            if code_only && !mono {
                return None;
            }
            let at = text.galley.job.text.find(token)?;
            let chars = text.galley.job.text[..at].chars().count();
            let left = text
                .galley
                .pos_from_ccursor(egui::text::CCursor::new(chars));
            let right = text
                .galley
                .pos_from_ccursor(egui::text::CCursor::new(chars + token.chars().count()));
            let rect = egui::Rect::from_min_max(left.min, egui::pos2(right.min.x, left.max.y))
                .translate(text.pos.to_vec2());
            within.contains(rect.center()).then_some(rect)
        })
    };
    // The token in the code (the monospace font) when it is drawn; else in a
    // card's title, which names it too.
    found(true)
        .or_else(|| found(false))
        .unwrap_or_else(|| panic!("token {token} not painted within {within:?}"))
}

#[test]
fn edge_endpoints_touch_the_usage_and_definition_glyphs_at_different_zooms() {
    assert_glyph_endpoints(spatialcoding::canvas::semantic::CanvasMode::Classic);
}

#[test]
fn semantic_code_edges_touch_the_same_source_and_definition_glyphs() {
    assert_glyph_endpoints(spatialcoding::canvas::semantic::CanvasMode::Code);
}

#[test]
fn semantic_module_edge_ends_inside_the_destination_file_on_its_scope_card() {
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::edges::style::RelationshipType;

    let fx = fixture();
    let mut app = app_with(&fx);
    let source = app.open(&fx.path("src/main.rs"));
    let target = app.open(&fx.path("src/util.rs"));
    app.set_size(Vec2::new(2300.0, 900.0));
    {
        let s = app.app_state_mut();
        s.left_panel = None;
        s.settings.canvas_mode = CanvasMode::Module;
        s.viewport.zoom = 0.50;
        s.viewport.target_zoom = 0.50;
        s.edge_style.show_all = false;
        s.edge_style.relationships[RelationshipType::Imports.index()].visible = false;
        s.node_store.get_file_mut(source).unwrap().position = Pos2::ZERO;
        s.node_store.get_file_mut(target).unwrap().position = Pos2::new(900.0, 0.0);
        s.selection.select(source);
    }
    app.show_at(Pos2::ZERO, Pos2::new(220.0, 240.0));
    let s = app.app_state();
    let target_rect = s.viewport.world_to_screen_rect(
        s.node_store
            .get_file(target)
            .unwrap()
            .world_rect(s.settings.node_width, s.settings.font_size),
    );
    let hello = painted_token_rect(&app, "hello", target_rect);
    let tip = frame_shapes(&app)
        .into_iter()
        .find_map(|shape| match shape {
            egui::Shape::CubicBezier(b) => Some(b.points[3]),
            _ => None,
        })
        .expect("draws the focused reference");
    // On the card, which is a little inside the file, not on the file's border.
    assert!(target_rect.contains(tip) && tip.x > target_rect.left() + 2.0, "{tip:?} in {target_rect:?}");
    assert!(tip.x < hello.left() && tip.y >= hello.top());
}

fn assert_glyph_endpoints(mode: spatialcoding::canvas::semantic::CanvasMode) {
    let fx = fixture();
    let mut app = app_with(&fx);
    let source = app.open(&fx.path("src/main.rs"));
    let target = app.open(&fx.path("src/util.rs"));
    app.set_size(Vec2::new(2400.0, 900.0));
    {
        let s = app.app_state_mut();
        s.settings.canvas_mode = mode;
        // Glyph anchors are the Ports-off mode.
        s.edge_style.show_ports = false;
        s.edge_style.show_all = false;
        s.left_panel = None;
        s.edge_style.relationships
            [spatialcoding::edges::style::RelationshipType::Imports.index()]
        .visible = false;
        s.node_store.get_file_mut(source).unwrap().position = Pos2::ZERO;
        s.node_store.get_file_mut(target).unwrap().position = Pos2::new(900.0, 0.0);
        s.selection.select(source);
    }
    let zooms = if mode == spatialcoding::canvas::semantic::CanvasMode::Code {
        [0.75, 0.9, 1.0]
    } else {
        [0.6, 1.0, 1.4]
    };
    for zoom in zooms {
        app.app_state_mut().viewport.zoom = zoom;
        app.app_state_mut().viewport.target_zoom = zoom;
        app.show_at(Pos2::new(800.0, 60.0), Pos2::new(1200.0, 300.0));
        let screen_rect = |id| {
            let s = app.app_state();
            s.viewport.world_to_screen_rect(
                s.node_store
                    .get_file(id)
                    .unwrap()
                    .world_rect(s.settings.node_width, s.settings.font_size),
            )
        };
        let usage = painted_token_rect(&app, "hello", screen_rect(source));
        let definition = painted_token_rect(&app, "hello", screen_rect(target));
        let endpoints = frame_shapes(&app)
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::CubicBezier(b) => Some((b.points[0], b.points[3])),
                _ => None,
            })
            .unwrap();
        assert!(
            (endpoints.0 - usage.right_center()).length() < 1.5,
            "source must touch the usage name at zoom {zoom}: {endpoints:?} vs {usage:?}"
        );
        assert!(
            (endpoints.1 - definition.left_center()).length() < 1.5,
            "arrow must touch the definition name at zoom {zoom}: {endpoints:?} vs {definition:?}"
        );
    }
}

#[test]
fn ports_mark_connected_lines_on_the_border_and_edges_end_there() {
    let fx = fixture();
    let mut app = app_with(&fx);
    let source = app.open(&fx.path("src/main.rs"));
    let target = app.open(&fx.path("src/util.rs"));
    app.set_size(Vec2::new(2400.0, 900.0));
    {
        let s = app.app_state_mut();
        s.left_panel = None;
        assert!(s.edge_style.show_ports, "ports are on by default");
        s.edge_style.show_all = false;
        s.edge_style.relationships
            [spatialcoding::edges::style::RelationshipType::Imports.index()]
        .visible = false;
        s.node_store.get_file_mut(source).unwrap().position = Pos2::ZERO;
        s.node_store.get_file_mut(target).unwrap().position = Pos2::new(900.0, 0.0);
        s.selection.select(source);
    }
    app.show_at(Pos2::new(800.0, 60.0), Pos2::new(1200.0, 300.0));
    let s = app.app_state();
    let edge = s
        .edge_store
        .all_edges()
        .find(|e| e.relationship == spatialcoding::edges::style::RelationshipType::References)
        .unwrap();
    let port = |id, line: usize, right: bool| {
        let node = s.node_store.get_file(id).unwrap();
        let rect = node.world_rect(s.settings.node_width, s.settings.font_size);
        let y = node.line_anchor_y(line, s.settings.font_size).unwrap();
        let x = if right { rect.right() } else { rect.left() };
        s.viewport.world_to_screen(Pos2::new(x, y))
    };
    let usage_port = port(source, edge.source_span.unwrap().start, true);
    let definition_port = port(target, edge.target_span.unwrap().start, false);
    let shapes = frame_shapes(&app);
    let endpoints = shapes
        .iter()
        .find_map(|shape| match shape {
            egui::Shape::CubicBezier(b) => Some((b.points[0], b.points[3])),
            _ => None,
        })
        .unwrap();
    assert!(
        (endpoints.0 - usage_port).length() < 0.5,
        "{endpoints:?} vs {usage_port:?}"
    );
    assert!(
        (endpoints.1 - definition_port).length() < 0.5,
        "{endpoints:?} vs {definition_port:?}"
    );
    for at in [usage_port, definition_port] {
        assert!(
            shapes.iter().any(|shape| matches!(
                shape,
                egui::Shape::Circle(c) if (c.center - at).length() < 0.5 && c.fill.a() > 0
            )),
            "a port circle is painted at {at:?}"
        );
        assert!(
            shapes.iter().any(|shape| matches!(
                shape,
                egui::Shape::Rect(r) if r.rect.min.y < at.y && at.y < r.rect.max.y
                    && r.rect.width() > 100.0 && r.fill.a() > 0 && r.fill.a() < 80
            )),
            "a translucent band marks the row at {at:?}"
        );
    }

    app.app_state_mut().edge_style.show_ports = false;
    app.run();
    assert!(
        !frame_shapes(&app).iter().any(|shape| matches!(
            shape,
            egui::Shape::Circle(c) if (c.center - usage_port).length() < 0.5
        )),
        "Ports off paints no circles"
    );

    // Title-only zoom draws blocks: no ports even with Ports on.
    {
        let s = app.app_state_mut();
        s.edge_style.show_ports = true;
        s.viewport.zoom = 0.08;
        s.viewport.target_zoom = 0.08;
    }
    app.run();
    // (The rail's orange agent dot is a circle too, but it is not on the canvas.)
    let canvas = app.app_state().canvas_rect;
    assert!(
        !frame_shapes(&app)
            .iter()
            .any(|shape| matches!(shape, egui::Shape::Circle(c) if canvas.contains(c.center))),
        "title-only zoom paints no ports"
    );
}

#[test]
fn file_nodes_show_and_navigate_to_code_after_line_fifty() {
    use spatialcoding::nodes::file_node::{line_height, CODE_PADDING, HEADER_HEIGHT};
    let fx = fixture();
    let content = "// filler\n".repeat(119) + "pub fn last_line() {}\n";
    std::fs::write(fx.path("src/util.rs"), content).unwrap();
    std::fs::write(
        fx.path("src/main.rs"),
        "mod util;\nfn main() { util::last_line(); }\n",
    )
    .unwrap();
    let mut app = app_with(&fx);
    // The edge must arrive from the right: keep the grid placement (main.rs
    // right of util.rs) instead of the auto layout's importer-left order.
    app.app_state_mut().layout_settings.auto_layout = false;
    app.app_state_mut().edge_style.show_ports = false;
    app.app_state_mut().edge_style.show_all = false;
    app.app_state_mut().edge_style.relationships
        [spatialcoding::edges::style::RelationshipType::Imports.index()]
    .visible = false;
    let id = app.open(&fx.path("src/util.rs"));
    app.open(&fx.path("src/main.rs"));
    let s = app.app_state();
    let node = s.node_store.get_file(id).unwrap();
    let last_y =
        node.position.y + HEADER_HEIGHT + CODE_PADDING + 119.5 * line_height(s.settings.font_size);
    assert!(
        node.world_rect(s.settings.node_width, s.settings.font_size)
            .bottom()
            > last_y,
        "node must include the complete file"
    );
    spatialcoding::workspace::focus_location(app.app_state_mut(), &fx.path("src/util.rs"), 119);
    app.run();
    assert!(
        frame_shapes(&app).iter().any(
            |shape| matches!(shape, egui::Shape::Text(t) if t.galley.job.text.contains("last_line"))
        ),
        "last source line must be painted"
    );
    let s = app.app_state();
    let last_on_screen = s.viewport.world_to_screen(Pos2::new(
        s.node_store.get_file(id).unwrap().position.x,
        last_y,
    ));
    assert!(
        (300.0..600.0).contains(&last_on_screen.y),
        "navigation reaches the real line, not line 50"
    );
    let file_rect = s.viewport.world_to_screen_rect(
        s.node_store
            .get_file(id)
            .unwrap()
            .world_rect(s.settings.node_width, s.settings.font_size),
    );
    let name = painted_token_rect(&app, "last_line", file_rect);
    let target = frame_shapes(&app)
        .iter()
        .find_map(|shape| match shape {
            egui::Shape::CubicBezier(b) => Some(b.points[3]),
            _ => None,
        })
        .unwrap();
    assert!(
        (target - name.left_center()).length() < 1.5,
        "edge reaches a late definition on its left border side, as the reference does"
    );
}

#[test]
fn minified_edges_touch_identifier_bars_and_collapsed_nodes_use_header_fallbacks() {
    use spatialcoding::nodes::file_node::{line_height, CODE_PADDING, CODE_PAD_X, HEADER_HEIGHT};
    let fx = fixture();
    let mut app = app_with(&fx);
    let source = app.open(&fx.path("src/main.rs"));
    let target = app.open(&fx.path("src/util.rs"));
    {
        let s = app.app_state_mut();
        s.edge_style.show_ports = false;
        s.edge_style.show_all = false;
        s.left_panel = None;
        s.edge_style.relationships
            [spatialcoding::edges::style::RelationshipType::Imports.index()]
        .visible = false;
        s.node_store.get_file_mut(source).unwrap().position = Pos2::ZERO;
        s.node_store.get_file_mut(target).unwrap().position = Pos2::new(900.0, 0.0);
        s.viewport.zoom = 0.25;
        s.viewport.target_zoom = 0.25;
        s.edge_style.hide_short_pct = 0.0;
        s.selection.select(source);
    }
    app.show_at(Pos2::new(800.0, 60.0), CANVAS_SPOT);
    let s = app.app_state();
    let edge = s
        .edge_store
        .all_edges()
        .find(|e| e.relationship == spatialcoding::edges::style::RelationshipType::References)
        .unwrap();
    let name = edge.name_span.unwrap();
    let node = s.node_store.get_file(target).unwrap();
    let line = node.content.lines().nth(name.line).unwrap();
    let col = line[..name.start_byte].chars().count() as f32;
    let expected = s.viewport.world_to_screen(egui::pos2(
        node.position.x + CODE_PAD_X + col * s.settings.font_size * 0.6,
        node.position.y
            + HEADER_HEIGHT
            + CODE_PADDING
            + (name.line as f32 + 0.5) * line_height(s.settings.font_size),
    ));
    let end = |app: &App| {
        frame_shapes(app)
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::CubicBezier(b) => Some(b.points[3]),
                _ => None,
            })
            .unwrap()
    };
    assert!(
        (end(&app) - expected).length() < 0.01,
        "minified edge touches the name bar"
    );

    app.app_state_mut()
        .node_store
        .get_file_mut(target)
        .unwrap()
        .collapsed = true;
    // A collapsed long file showing no lines: the definition's line is cut
    // off, so its edge ends on the "Long file" marker row, at the left border.
    app.app_state_mut()
        .node_store
        .get_file_mut(target)
        .unwrap()
        .shown_lines = 0;
    app.run();
    let s = app.app_state();
    let node = s.node_store.get_file(target).unwrap();
    let fallback = s.viewport.world_to_screen(egui::pos2(
        node.position.x,
        node.line_anchor_y(name.line, s.settings.font_size).unwrap(),
    ));
    assert!(
        (end(&app) - fallback).length() < 0.01,
        "a cut-off definition attaches to the marker row: {:?} vs {fallback:?}",
        end(&app)
    );
}

/// Locate a real painted token, not an approximation of the monospace advance.
pub fn token_center(app: &App, token: &str) -> Pos2 {
    fn in_shape(shape: &egui::Shape, token: &str, clip: egui::Rect) -> Option<Pos2> {
        if let egui::Shape::Vec(shapes) = shape {
            return shapes.iter().find_map(|s| in_shape(s, token, clip));
        }
        let egui::Shape::Text(text) = shape else {
            return None;
        };
        let at = text.galley.job.text.find(token)?;
        let chars = text.galley.job.text[..at].chars().count();
        let left = text
            .galley
            .pos_from_ccursor(egui::text::CCursor::new(chars));
        let right = text
            .galley
            .pos_from_ccursor(egui::text::CCursor::new(chars + token.chars().count()));
        let at = text.pos + egui::vec2((left.min.x + right.min.x) * 0.5, left.center().y);
        clip.contains(at).then_some(at)
    }
    app.output()
        .shapes
        .iter()
        .find_map(|clipped| in_shape(&clipped.shape, token, clipped.clip_rect))
        .unwrap_or_else(|| panic!("token not painted: {token}"))
}

pub fn symbol_canvas() -> (App, Fixture, u64, u64) {
    let fx = fixture();
    std::fs::write(
        fx.path("web/a.ts"),
        "export const value = 1;\nexport function greet() {}\nexport class Client {}\n",
    )
    .unwrap();
    std::fs::write(
        fx.path("web/app.ts"),
        "console.log(value);\ngreet();\nnew Client();\n",
    )
    .unwrap();
    let mut app = app_with(&fx);
    let uses = app.open(&fx.path("web/app.ts"));
    let defs = app.open(&fx.path("web/a.ts"));
    {
        let s = app.app_state_mut();
        s.node_store.get_file_mut(defs).unwrap().position = Pos2::ZERO;
        s.node_store.get_file_mut(uses).unwrap().position = Pos2::new(900.0, 0.0);
        s.viewport.zoom = 1.0;
        s.viewport.target_zoom = 1.0;
        s.left_panel = None;
        // Pinning a symbol would open the files of its results (Auto Open
        // Matches); these tests are about what a click selects and draws.
        s.settings.lsp.auto_open_matches = false;
    }
    app.show_at(Pos2::new(350.0, 40.0), CANVAS_SPOT);
    (app, fx, uses, defs)
}

fn bright_edges(app: &App) -> usize {
    frame_shapes(app)
        .iter()
        .filter(|shape| match shape {
            egui::Shape::CubicBezier(b) => matches!(b.stroke.color,
            egui::epaint::ColorMode::Solid(c) if c.to_srgba_unmultiplied()[3] > 200),
            _ => false,
        })
        .count()
}

#[test]
fn clicking_variable_function_and_class_names_focuses_only_their_edges() {
    let (mut app, _fx, _, defs) = symbol_canvas();
    assert_eq!(app.app_state().edge_store.all_edges().count(), 3);
    for name in ["value", "greet", "Client"] {
        let at = token_center(&app, name);
        click_at(&mut app, at, Modifiers::NONE);
        assert_eq!(app.app_state().selection.symbols().len(), 1, "{name}");
        assert_eq!(app.app_state().selection.symbols()[0].node_id, defs);
        assert_eq!(
            bright_edges(&app),
            1,
            "only {name}'s edge, not all file dependencies"
        );
    }
}

#[test]
fn shift_click_toggles_symbols_and_file_or_empty_click_and_escape_clear_them() {
    let (mut app, _fx, _, defs) = symbol_canvas();
    let a = token_center(&app, "value");
    let b = token_center(&app, "greet");
    click_at(&mut app, a, Modifiers::NONE);
    click_at(&mut app, b, Modifiers::SHIFT);
    assert_eq!(app.app_state().selection.symbols().len(), 2);
    assert_eq!(bright_edges(&app), 2);
    click_at(&mut app, a, Modifiers::SHIFT);
    assert_eq!(app.app_state().selection.symbols().len(), 1);
    assert_eq!(bright_edges(&app), 1);

    // Blank padding in the file keeps ordinary whole-file selection available.
    let padding = app
        .app_state()
        .viewport
        .world_to_screen(Pos2::new(600.0, 10.0));
    click_at(&mut app, padding, Modifiers::NONE);
    assert_eq!(app.selected(), [defs]);
    assert!(app.app_state().selection.symbols().is_empty());
    assert_eq!(bright_edges(&app), 3);
    click_at(&mut app, a, Modifiers::NONE);
    app.press_key(egui::Key::Escape);
    app.run();
    assert!(app.app_state().selection.symbols().is_empty());
    click_at(&mut app, a, Modifiers::NONE);
    click_at(&mut app, Pos2::new(800.0, 800.0), Modifiers::NONE);
    assert!(app.app_state().selection.symbols().is_empty());
}

#[test]
fn clicking_an_lsp_usage_selects_its_definition_without_moving_the_camera() {
    let (mut app, _fx, uses, defs) = symbol_canvas();
    app.show_at(Pos2::new(1100.0, 40.0), CANVAS_SPOT);
    let before = app.app_state().viewport.offset;
    let at = token_center(&app, "greet");
    click_at(&mut app, at, Modifiers::NONE);
    let s = app.app_state();
    assert_eq!(
        s.selection.primary,
        Some(uses),
        "clicked file remains the drag target"
    );
    assert_eq!(s.selection.symbols().len(), 1);
    assert_eq!(s.selection.symbols()[0].node_id, defs);
    assert_eq!(s.viewport.offset, before);
    spatialcoding::workspace::remove_nodes(app.app_state_mut(), &[defs]);
    assert!(
        app.app_state().selection.symbols().is_empty(),
        "closed definitions cannot leave stale focus"
    );
}

#[test]
fn an_unreferenced_definition_is_selectable_and_edge_rebuilds_keep_symbol_focus() {
    let (mut app, _fx, uses, defs) = symbol_canvas();
    let at = token_center(&app, "greet");
    click_at(&mut app, at, Modifiers::NONE);
    let selected = app.app_state().selection.symbols().to_vec();
    spatialcoding::workspace::rebuild_edges(app.app_state_mut());
    app.settle_edges();
    assert_eq!(app.app_state().selection.symbols(), selected);
    assert_eq!(bright_edges(&app), 1, "focus is independent of edge IDs");

    spatialcoding::workspace::remove_nodes(app.app_state_mut(), &[uses]);
    app.app_state_mut().selection.clear();
    app.run();
    let at = token_center(&app, "greet");
    click_at(&mut app, at, Modifiers::NONE);
    assert_eq!(app.app_state().selection.symbols().len(), 1);
    assert_eq!(app.app_state().selection.symbols()[0].node_id, defs);
    assert_eq!(bright_edges(&app), 0, "there are no cross-file edges left");
    let spans = app
        .app_state()
        .edge_store
        .focused_spans(&app.app_state().selection, &app.app_state().edge_style);
    assert_eq!(spans[&defs].len(), 1, "the declaration stays marked");
}

fn first_index(app: &App, pred: impl Fn(&egui::Shape) -> bool) -> Option<usize> {
    frame_shapes(app).iter().position(pred)
}

#[test]
fn the_web_is_drawn_below_the_nodes_and_the_selection_above_them() {
    let fx = fixture();
    let mut app = app_with(&fx);
    let main = app.open(&fx.path("src/main.rs"));
    let util = app.open(&fx.path("src/util.rs"));
    {
        let s = app.app_state_mut();
        s.node_store.get_file_mut(main).unwrap().position = Pos2::new(0.0, 0.0);
        s.node_store.get_file_mut(util).unwrap().position = Pos2::new(900.0, 0.0);
        s.viewport.zoom = 0.6;
        s.viewport.target_zoom = 0.6;
        s.right_panel = None;
    }
    app.show_at(Pos2::new(800.0, 60.0), Pos2::new(700.0, 300.0));
    let is_edge = |s: &egui::Shape| matches!(s, egui::Shape::CubicBezier(_));
    let is_code =
        |s: &egui::Shape| matches!(s, egui::Shape::Text(t) if t.galley.job.text.contains("hello"));

    let (edge, code) = (
        first_index(&app, is_edge).unwrap(),
        first_index(&app, is_code).unwrap(),
    );
    assert!(
        edge < code,
        "the idle web ({edge}) lies below the code ({code})"
    );

    app.app_state_mut().selection.select(main);
    app.run();
    let shapes = frame_shapes(&app);
    let last_edge = shapes.iter().rposition(is_edge).unwrap();
    let last_code = shapes.iter().rposition(is_code).unwrap();
    assert!(
        last_edge > last_code,
        "the selection's edge ({last_edge}) is over the code ({last_code})"
    );
}

#[test]
fn edges_leave_the_importer_on_the_right_border_and_enter_the_exported_file_on_the_left() {
    let fx = fixture();
    let mut app = app_with(&fx);
    let main = app.open(&fx.path("src/main.rs"));
    let util = app.open(&fx.path("src/util.rs"));
    {
        let s = app.app_state_mut();
        // The dependency lies to the LEFT of its importer: a backwards edge.
        s.node_store.get_file_mut(util).unwrap().position = Pos2::new(0.0, 0.0);
        s.node_store.get_file_mut(main).unwrap().position = Pos2::new(900.0, 0.0);
        s.viewport.zoom = 0.6;
        s.viewport.target_zoom = 0.6;
        s.right_panel = None;
    }
    app.show_at(Pos2::new(800.0, 60.0), Pos2::new(700.0, 300.0));
    let s = app.app_state();
    let rect = |id| {
        s.viewport.world_to_screen_rect(
            s.node_store
                .get_file(id)
                .unwrap()
                .world_rect(s.settings.node_width, s.settings.font_size),
        )
    };
    let (importer, exported) = (rect(main), rect(util));
    let ends: Vec<(Pos2, Pos2)> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::CubicBezier(b) => Some((b.points[0], b.points[3])),
            _ => None,
        })
        .collect();
    assert!(!ends.is_empty());
    for (start, end) in ends {
        assert!(
            (start.x - importer.right()).abs() < 2.0,
            "starts on the importer's right border: {start:?} vs {importer:?}"
        );
        assert!(
            (end.x - exported.left()).abs() < 2.0,
            "ends on the exported file's left border: {end:?} vs {exported:?}"
        );
    }
}

#[test]
fn a_long_file_shows_its_first_lines_and_a_marker_row_that_expands_it() {
    let fx = fixture();
    let body: String = (1..=40).map(|i| format!("let line{i} = {i};\n")).collect();
    std::fs::write(fx.path("src/long.rs"), body).unwrap();
    let mut app = app_with(&fx);
    app.app_state_mut().settings.files.long_max_lines = 10;
    let id = app.open(&fx.path("src/long.rs"));
    {
        let s = app.app_state_mut();
        s.viewport.zoom = 1.0;
        s.viewport.target_zoom = 1.0;
        s.right_panel = None;
        s.left_panel = None;
    }
    let center = app.node_center(id);
    app.show_at(center, CANVAS_SPOT);

    let node = app.app_state().node_store.get_file(id).unwrap();
    assert_eq!((node.code_lines(), node.visible_lines()), (10, 11));
    let texts: Vec<String> = frame_shapes(&app)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("line10 ")),
        "line 10 is drawn"
    );
    assert!(
        !texts.iter().any(|t| t.contains("line11 ")),
        "line 11 is cut off"
    );
    let marker = frame_shapes(&app)
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.job.text.starts_with("Long file") => {
                Some(t.visual_bounding_rect().center())
            }
            _ => None,
        })
        .expect("the Long file row is painted");
    assert!(texts.iter().any(|t| t.contains("30 more lines")));

    click_at(&mut app, marker, Modifiers::NONE);
    app.run();
    let node = app.app_state().node_store.get_file(id).unwrap();
    assert!(
        !node.collapsed && node.visible_lines() == 40,
        "clicking the row shows the whole file"
    );
}

#[test]
fn the_file_name_sticks_to_the_top_when_the_node_top_scrolls_off_and_the_hovered_line_gets_a_band()
{
    let fx = fixture();
    let body: String = (1..=30).map(|i| format!("let line{i} = {i};\n")).collect();
    std::fs::write(fx.path("src/long.rs"), body).unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&fx.path("src/long.rs"));
    {
        let s = app.app_state_mut();
        s.viewport.zoom = 1.0;
        s.viewport.target_zoom = 1.0;
        s.right_panel = None;
        s.left_panel = None;
    }
    let center = app.node_center(id);
    app.show_at(center, CANVAS_SPOT);
    let canvas = app.app_state().canvas_rect;
    let name_texts = |app: &App| -> Vec<egui::Rect> {
        frame_shapes(app)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) if t.galley.job.text == "long.rs" => {
                    Some(t.visual_bounding_rect())
                }
                _ => None,
            })
            .collect()
    };
    let node_top = |app: &App| {
        let s = app.app_state();
        s.viewport
            .world_to_screen(s.node_store.get_file(id).unwrap().position)
            .y
    };
    assert!(
        node_top(&app) > canvas.top() + 20.0,
        "the node top is on screen"
    );

    // Scroll the node up until its top is above the canvas.
    app.app_state_mut().viewport.offset.y -= 300.0;
    app.run();
    assert!(node_top(&app) < canvas.top(), "the node top scrolled off");
    let pills = name_texts(&app);
    assert!(
        pills
            .iter()
            .any(|r| r.top() >= canvas.top() && r.bottom() < canvas.top() + 40.0),
        "the name sits at the top of the canvas as a pill: {pills:?} in {canvas:?}"
    );

    // The pointer over a code line paints a faint band on it: blue at Classic.
    let at = Pos2::new(canvas.center().x, canvas.center().y - 60.0);
    app.input_mut().events.push(egui::Event::PointerMoved(at));
    app.step();
    let bands = frame_shapes(&app)
        .iter()
        .filter(
            |s| matches!(s, egui::Shape::Rect(r) if r.fill == spatialcoding::canvas::classic::hover_band()),
        )
        .count();
    assert_eq!(
        bands,
        1,
        "one band under the pointer; hover {:?}, alphas {:?}",
        app.app_state().hover_screen,
        frame_shapes(&app)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Rect(r) if r.fill.a() < 40 && r.fill.a() > 0 => Some(r.fill),
                _ => None,
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn g_and_shift_g_step_the_detail_level_and_the_command_sets_it() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let mut app = app_with(&fx);
    let id = app.open(&fx.path("src/main.rs"));
    app.show_at(app.node_position(id), CANVAS_SPOT);
    let level = |app: &App| app.app_state().canvas_mode();

    // From the plain canvas, G turns the levels on where the zoom is.
    assert_eq!(level(&app), CanvasMode::Classic);
    let zoom_before = app.app_state().viewport.zoom;
    app.press_key(Key::G);
    app.run();
    assert_eq!(level(&app), CanvasMode::for_zoom(zoom_before));
    assert_eq!(app.app_state().viewport.zoom, zoom_before, "turning the levels on does not zoom");

    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Package, None);
    app.run();
    app.press_key(Key::G);
    app.run();
    assert_eq!(level(&app), CanvasMode::Module);
    assert_eq!(app.app_state().viewport.zoom, CanvasMode::Module.preset_zoom().unwrap());
    app.press_key_modifiers(Modifiers::SHIFT, Key::G);
    app.run();
    assert_eq!(level(&app), CanvasMode::Package);
    app.press_key_modifiers(Modifiers::SHIFT, Key::G);
    app.run();
    app.press_key_modifiers(Modifiers::SHIFT, Key::G);
    app.run();
    assert_eq!(level(&app), CanvasMode::Architecture, "there is nothing below Architecture");

    let command = spatialcoding::commands::find("viewport:setDetailLevel").unwrap();
    let ok = (command.run)(app.app_state_mut(), &serde_json::json!({ "level": "code" }));
    assert_eq!(ok.unwrap()["level"], "code");
    assert_eq!(level(&app), CanvasMode::Code);
    let err = (command.run)(app.app_state_mut(), &serde_json::json!({ "level": "zoomed" }));
    assert!(err.is_err());
    assert_eq!(level(&app), CanvasMode::Code, "a bad name changes nothing");
}

#[test]
fn following_a_reference_from_a_higher_level_reads_it_as_code() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let path = fx.path("src/main.rs");
    let mut app = app_with(&fx);
    let id = app.open(&path);
    app.show_at(app.node_position(id), CANVAS_SPOT);
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    spatialcoding::workspace::focus_location(app.app_state_mut(), &path, 0);
    app.settle_edges();
    assert_eq!(app.app_state().canvas_mode(), CanvasMode::Code);
    assert_eq!(app.app_state().viewport.zoom, 1.0);
}

#[test]
fn module_cards_show_the_name_the_kind_and_the_visibility_of_a_rust_construct() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let path = fx.path("src/shapes.rs");
    std::fs::write(
        &path,
        "pub struct Circle {\n    r: f32,\n}\n\nimpl Circle {\n    pub fn area(&self) -> f32 {\n        self.r * self.r\n    }\n    fn hidden(&self) {}\n}\n",
    )
    .unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&path);
    app.show_at(app.node_position(id), Pos2::new(400.0, 300.0));
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    let texts: Vec<String> = frame_shapes(&app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    for expected in ["Circle", "STRUCT", "PUBLIC", "IMPL", "area", "METHOD", "hidden", "r", "FIELD"] {
        assert!(texts.iter().any(|s| s == expected), "{expected:?} not painted in {texts:?}");
    }
    assert_eq!(texts.iter().filter(|s| *s == "PUBLIC").count(), 2, "the struct and `area`, not `hidden` or the field");
}

/// The fills of the rectangles drawn this frame.
fn rect_fills(app: &App) -> Vec<egui::Color32> {
    frame_shapes(app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(rect) => Some(rect.fill),
            _ => None,
        })
        .collect()
}

#[test]
fn package_ghosts_follow_the_module_cards_two_levels_deep_without_names() {
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::model::Hue;

    let fx = fixture();
    let path = fx.path("src/shapes.rs");
    std::fs::write(
        &path,
        "use std::fmt;\n\npub struct Circle {\n    r: f32,\n}\n\nimpl Circle {\n    fn area(&self) -> f32 {\n        self.r\n    }\n}\n\nfn helper() {}\n\npub trait Shape {}\n",
    )
    .unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&path);
    app.show_at(app.node_position(id), Pos2::new(400.0, 300.0));
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Package, None);
    app.run();
    let fills = rect_fills(&app);
    for hue in [Hue::Type, Hue::Impl, Hue::Method, Hue::Trait, Hue::Field] {
        assert!(fills.contains(&scope_palette(hue).bg), "a {hue:?} ghost is drawn");
    }
    // A ghost of the second level is inside the ghost of its container: the
    // field in the struct, the method in the impl.
    let ghosts_of = |app: &App, hue: Hue| -> Vec<egui::Rect> {
        frame_shapes(app)
            .into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == scope_palette(hue).bg => Some(rect.rect),
                _ => None,
            })
            .collect()
    };
    let (structs, fields) = (ghosts_of(&app, Hue::Type), ghosts_of(&app, Hue::Field));
    assert!(fields.iter().all(|field| structs.iter().any(|outer| outer.contains_rect(*field) && outer.width() > field.width())), "{structs:?} {fields:?}");
    let (impls, methods) = (ghosts_of(&app, Hue::Impl), ghosts_of(&app, Hue::Method));
    assert_eq!(impls.len(), 1);
    assert!(methods.iter().any(|method| impls[0].contains_rect(*method)), "`area` is inside the impl: {impls:?} {methods:?}");
    assert!(methods.iter().any(|method| !impls[0].intersects(*method)), "`helper` is at the top of the file");
    // The line of the import is a strip one or two pixels tall, in the neutral color of a file.
    let strip = scope_palette(Hue::File).border;
    assert!(
        frame_shapes(&app).into_iter().any(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.fill == strip && (1.0..=2.0).contains(&rect.rect.height()))),
        "the import is a thin strip"
    );
    // A ghost carries no text: the file's title is all that is written.
    let package_texts: Vec<String> = frame_shapes(&app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    for name in ["Circle", "area", "helper", "Shape"] {
        assert!(!package_texts.iter().any(|s| s == name), "`{name}` is written at Package");
    }
    assert!(package_texts.iter().any(|s| s == "shapes.rs") && package_texts.iter().any(|s| s == "file"));
    // From Package to Module the same construct gets its name.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    let module_texts: Vec<String> = frame_shapes(&app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(module_texts.iter().any(|s| s == "Circle"));
    // The same hue colors the struct's card at Module and at Code.
    let outline = scope_palette(Hue::Type).border;
    let outlines = |app: &App| -> Vec<egui::Color32> {
        frame_shapes(app)
            .into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) => Some(rect.stroke.color),
                _ => None,
            })
            .collect()
    };
    assert!(outlines(&app).contains(&outline), "Module draws the struct card in the Type hue");
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Code, None);
    app.run();
    assert!(outlines(&app).contains(&outline), "Code draws it in the same hue");
}

#[test]
fn resting_on_a_block_shows_the_context_bar_and_callers_opens_the_trace_tray() {
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::trace::Direction;

    let fx = fixture();
    let path = fx.path("src/scopes.ts");
    std::fs::write(
        &path,
        "class Counter {\n    read() {\n        return 1;\n    }\n    reset() {\n        return 0;\n    }\n}\n",
    )
    .unwrap();
    let mut app = app_with_stepping(&fx, 1.0 / 60.0);
    let id = app.open(&path);
    app.show_at(app.node_position(id), Pos2::new(400.0, 300.0));
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    let canvas = app.app_state().canvas_rect;
    let read = painted_token_rect(&app, "read", canvas).center();

    // Not at once: the pointer has to rest.
    app.input_mut().events.push(egui::Event::PointerMoved(read));
    for _ in 0..5 {
        app.step();
    }
    assert!(app.query_by_label("Callers").is_none(), "the bar waits for the pointer to rest");
    for _ in 0..40 {
        app.step();
    }
    for label in ["Explore", "Callers", "Dependencies"] {
        assert!(app.query_by_label(label).is_some(), "{label} is on the bar");
    }

    // Leaving the block takes the bar away.
    app.input_mut().events.push(egui::Event::PointerMoved(Pos2::new(canvas.right() - 5.0, canvas.bottom() - 5.0)));
    for _ in 0..5 {
        app.step();
    }
    assert!(app.query_by_label("Callers").is_none());

    // Rest again and press Callers: the method is selected and the tray reads who uses it.
    app.input_mut().events.push(egui::Event::PointerMoved(read));
    for _ in 0..40 {
        app.step();
    }
    app.get_by_label("Callers").click();
    for _ in 0..5 {
        app.step();
    }
    let state = app.app_state();
    assert_eq!(state.selection.symbols()[0].span.start, 1, "the method `read` is selected");
    let trace = state.trace.as_ref().expect("the tray is open");
    assert_eq!(trace.direction(), Direction::Callers);
    assert!(trace.primary().as_str().ends_with("read()"), "the tray is about the method: {}", trace.primary());
    assert!(state.trace_request.is_none() && state.right_panel.is_none(), "the Dependency Edges panel is left alone");
    assert!(app.query_by_label("Callers").is_none(), "the bar closes after a choice");

    // Dependencies is the other way.
    app.input_mut().events.push(egui::Event::PointerMoved(Pos2::new(canvas.right() - 5.0, canvas.bottom() - 5.0)));
    for _ in 0..5 {
        app.step();
    }
    app.input_mut().events.push(egui::Event::PointerMoved(read));
    for _ in 0..40 {
        app.step();
    }
    app.get_by_label("Dependencies").click();
    for _ in 0..5 {
        app.step();
    }
    let trace = app.app_state().trace.as_ref().expect("the tray stays open");
    assert_eq!(trace.direction(), Direction::Dependencies);
    // The method was already selected, which the bar toggles: the tray is still about the method.
    assert!(trace.primary().as_str().ends_with("read()"), "{}", trace.primary());
}

#[test]
fn explore_selects_the_block_and_opens_the_tray_on_it_without_zooming() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let path = fx.path("src/scopes.ts");
    std::fs::write(&path, "class Counter {\n    read() {\n        return 1;\n    }\n}\n").unwrap();
    let mut app = app_with_stepping(&fx, 1.0 / 60.0);
    let id = app.open(&path);
    app.show_at(app.node_position(id), Pos2::new(300.0, 250.0));
    app.app_state_mut().settings.lsp.smooth_transition = false;
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Module, None);
    app.run();
    let canvas = app.app_state().canvas_rect;
    let read = painted_token_rect(&app, "read", canvas).center();
    let zoom = app.app_state().viewport.zoom;
    app.input_mut().events.push(egui::Event::PointerMoved(read));
    for _ in 0..40 {
        app.step();
    }
    app.get_by_label("Explore").click();
    for _ in 0..5 {
        app.step();
    }
    assert_eq!(app.app_state().selection.symbols()[0].span.start, 1);
    assert_eq!(app.app_state().viewport.zoom, zoom);
    let trace = app.app_state().trace.as_ref().expect("the tray is open on the block");
    assert!(trace.primary().as_str().ends_with("read()"), "{}", trace.primary());
    // The tray floats over the canvas, which keeps its room.
    assert_eq!(app.app_state().canvas_rect, canvas);
    assert!(app.app_state().trace_rect.is_some_and(|tray| canvas.contains_rect(tray)), "the tray is drawn inside the canvas");
}

/// The wires drawn this frame: the cubic curves (points, width) and the long
/// polylines (the loops of a cycle).
type Curve = ([Pos2; 4], f32, egui::epaint::ColorMode);

fn drawn_wires(app: &App) -> (Vec<Curve>, Vec<Vec<Pos2>>) {
    let shapes = frame_shapes(app);
    let curves = shapes
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::CubicBezier(b) => Some((b.points, b.stroke.width, b.stroke.color.clone())),
            _ => None,
        })
        .collect();
    let loops = shapes
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Path(p) if p.points.len() >= 8 && p.stroke.width >= 1.0 => Some(p.points.clone()),
            _ => None,
        })
        .collect();
    (curves, loops)
}

/// `main.rs` and `util.rs` placed `gap` world pixels apart, main on the left
/// (`forward`) or on the right, at the semantic `level` and `zoom`.
fn two_files_at(fx: &Fixture, level: spatialcoding::canvas::semantic::CanvasMode, zoom: f32, gap: f32, forward: bool) -> (App, u64, u64) {
    let mut app = app_with(fx);
    let main = app.open(&fx.path("src/main.rs"));
    let util = app.open(&fx.path("src/util.rs"));
    app.settle_edges();
    // The level first: Module and Code lay the files out again at the size
    // of their cards, which would undo the places given below.
    app.app_state_mut().settings.canvas_mode = level;
    app.run();
    {
        let state = app.app_state_mut();
        let (left, right) = if forward { (main, util) } else { (util, main) };
        state.node_store.get_file_mut(left).unwrap().position = Pos2::new(0.0, 0.0);
        state.node_store.get_file_mut(right).unwrap().position = Pos2::new(gap, 0.0);
        state.right_panel = None;
    }
    app.show_at(Pos2::new(gap / 2.0, 100.0), Pos2::new(700.0, 300.0));
    app.app_state_mut().viewport.zoom_to(zoom, Pos2::new(700.0, 300.0));
    app.run();
    (app, main, util)
}

#[test]
fn a_code_card_has_a_title_with_the_name_the_kind_and_the_visibility() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (app, _main, util) = two_files_at(&fx, CanvasMode::Code, 1.0, 900.0, true);
    let file = screen_rect(&app, util);
    let shown: Vec<String> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    // `pub fn hello() {}`: the title says what the card is, the code is below it.
    assert!(shown.iter().any(|s| s == "hello"), "{shown:?}");
    assert!(shown.iter().any(|s| s == "function"));
    assert!(shown.iter().any(|s| s == "PUBLIC"));
    let title = frame_shapes(&app)
        .iter()
        .find_map(|shape| match shape {
            // The title is in the proportional font, inside the file.
            egui::Shape::Text(text)
                if text.galley.job.text == "hello"
                    && file.contains(text.pos)
                    && text.galley.job.sections[0].format.font_id.family == egui::FontFamily::Proportional =>
            {
                Some(text.pos)
            }
            _ => None,
        })
        .unwrap();
    let code = painted_token_rect(&app, "hello", file);
    assert!(title.y < code.top(), "the title is above the declaration: {title:?} {code:?}");
    // The file is drawn as its cards: as tall as its source and the title of its card.
    let s = app.app_state();
    let node = s.node_store.get_file(util).unwrap();
    let cards = node.cards().expect("the file is drawn as its cards at Code");
    assert!(cards.y >= node.line_count as f32 + spatialcoding::canvas::semantic::TITLE_ROWS, "{cards:?}");
    assert_eq!(node.size(s.settings.node_width, s.settings.font_size).x, cards.x);
}

#[test]
fn a_type_says_how_many_impls_go_with_it_and_a_gated_item_shows_its_condition() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let mut app = app_with(&fx);
    let file = fx.path("src/groups.rs");
    std::fs::write(
        &file,
        "pub struct Cart { n: u8 }\n\nimpl Cart {\n    pub fn new() -> Self { Cart { n: 0 } }\n}\n\nimpl Default for Cart {\n    fn default() -> Self { Cart::new() }\n}\n\npub struct Lone { n: u8 }\n\n#[cfg(test)]\nmod tests {\n    fn check() {}\n}\n",
    )
    .unwrap();
    let id = app.open(&file);
    for level in [CanvasMode::Code, CanvasMode::Module] {
        app.app_state_mut().settings.canvas_mode = level;
        app.app_state_mut().viewport.zoom = 1.0;
        app.app_state_mut().viewport.target_zoom = 1.0;
        app.show_at(app.node_position(id), Pos2::new(420.0, 80.0));
        let shown: Vec<String> = frame_shapes(&app)
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(shown.iter().filter(|s| *s == "+ 2 impls").count(), 1, "{level:?}: Cart and its two impls: {shown:?}");
        assert!(!shown.iter().any(|s| s == "+ 1 impl" || s == "+ 0 impls"), "{level:?}: Lone has no impl and says nothing");
        assert_eq!(shown.iter().filter(|s| *s == "cfg(test)").count(), 1, "{level:?}: the gated module shows its condition");
    }
}

#[test]
fn every_label_of_a_semantic_level_is_large_enough_to_read() {
    use spatialcoding::canvas::semantic::{CanvasMode, MIN_LABEL_PX};

    let fx = fixture();
    for level in [CanvasMode::Architecture, CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
        let (mut app, main, _util) = two_files_at(&fx, level, 1.0, 900.0, true);
        spatialcoding::workspace::set_detail_level(app.app_state_mut(), level, None);
        app.run();
        let canvas = app.app_state().canvas_rect;
        let file = screen_rect(&app, main).intersect(canvas);
        let mut seen = 0;
        for shape in frame_shapes(&app) {
            let egui::Shape::Text(text) = shape else { continue };
            if !file.expand(40.0).contains(text.pos) {
                continue;
            }
            seen += 1;
            for section in &text.galley.job.sections {
                assert!(
                    section.format.font_id.size >= MIN_LABEL_PX - 0.01,
                    "{level:?}: {:?} is drawn at {} px",
                    text.galley.job.text,
                    section.format.font_id.size
                );
            }
        }
        assert!(seen > 0, "{level:?} draws a label");
    }
}

fn screen_rect(app: &App, id: u64) -> egui::Rect {
    screen_rect_in(app.app_state(), id)
}

fn screen_rect_in(s: &spatialcoding::state::AppState, id: u64) -> egui::Rect {
    s.viewport.world_to_screen_rect(s.node_store.get_file(id).unwrap().world_rect(s.settings.node_width, s.settings.font_size))
}

#[test]
fn semantic_wires_are_two_pixels_wide_on_the_screen_at_any_zoom() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    for level in [CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
        for zoom in [0.3_f32, 1.0] {
            let (app, _main, _util) = two_files_at(&fx, level, zoom, 1100.0, true);
            let (curves, loops) = drawn_wires(&app);
            assert!(loops.is_empty(), "a forward wire is not a loop");
            assert!(!curves.is_empty(), "{level:?} at {zoom}: a direct wire joins the two files");
            for (points, width, _) in &curves {
                // 2 px for one edge; 3 px where the level joins the two edges
                // of the files (`mod util;` and the call) into one wire.
                assert!(*width == 2.0 || *width == 3.0, "{level:?} at {zoom}: {width}");
                // The handles are 64 px, not a share of the distance.
                assert!(((points[1].x - points[0].x) - 64.0).abs() < 1.0 || (points[3] - points[0]).length() < 128.0, "{points:?}");
            }
        }
    }
}

#[test]
fn a_wire_that_goes_back_is_a_loop_in_the_semantic_levels_and_still_a_curve_in_classic() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, util) = two_files_at(&fx, CanvasMode::Module, 0.6, 1100.0, false);
    let (curves, loops) = drawn_wires(&app);
    assert!(!loops.is_empty(), "the importer is to the right of its dependency: a loop");
    assert!(
        loops.iter().all(|l| {
            let (first, last) = (l[0], l[l.len() - 1]);
            l.iter().any(|p| p.x > first.x + 20.0) && l.iter().any(|p| p.x < last.x - 20.0)
        }),
        "a loop leaves its start to the right and comes in from the left of its end"
    );
    assert!(
        curves.iter().all(|(_, _, color)| !matches!(color, egui::epaint::ColorMode::Solid(c) if c.r() > 0xc0 && c.g() < 0x60)),
        "no red backwards curve"
    );

    // The plain canvas keeps its red curve. It lays the files out again as
    // their source: put them back the wrong way round.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Classic, None);
    app.run();
    {
        let state = app.app_state_mut();
        state.node_store.get_file_mut(util).unwrap().position = Pos2::new(0.0, 0.0);
        state.node_store.get_file_mut(main).unwrap().position = Pos2::new(1100.0, 0.0);
    }
    app.show_at(Pos2::new(550.0, 100.0), Pos2::new(700.0, 300.0));
    app.run();
    let (curves, loops) = drawn_wires(&app);
    assert!(loops.is_empty());
    assert!(!curves.is_empty(), "Classic draws curves");
}

#[test]
fn a_very_long_wire_shows_only_its_two_ends() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (app, main, util) = two_files_at(&fx, CanvasMode::Module, 0.6, 6000.0, true);
    let canvas = app.app_state().canvas_rect;
    let (curves, loops) = drawn_wires(&app);
    assert!(loops.is_empty());
    assert!(!curves.is_empty() && curves.len() % 2 == 0, "two stubs a wire: {}", curves.len());
    for (points, _, _) in &curves {
        // The whole wire would be 3600 px long. A stub leaves its card, which is as
        // wide as its title, and crosses the rest of its file.
        assert!((points[3] - points[0]).length() < 0.75 * canvas.width(), "a stub is a short piece: {points:?}");
    }
    let (importer, exported) = (screen_rect(&app, main), screen_rect(&app, util));
    // A stub starts on the right of the card that holds the usage and ends on
    // the left of the card that holds the definition, both inside their files.
    assert!(curves.iter().any(|(p, _, _)| importer.expand(2.0).contains(p[0])), "a stub leaves the importer");
    assert!(curves.iter().any(|(p, _, _)| exported.expand(2.0).contains(p[3])), "a stub enters the dependency");
}

#[test]
fn a_wire_that_would_cross_a_third_file_is_drawn_as_two_ends() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, util) = two_files_at(&fx, CanvasMode::Module, 0.3, 2400.0, true);
    let (before, _) = drawn_wires(&app);
    assert!(before.iter().any(|(p, _, _)| (p[3] - p[0]).length() > 300.0), "one wire joins them");
    // Put another file between them, level with them, so the wire runs through it.
    let middle = app.open(&fx.path("web/a.ts"));
    app.settle_edges();
    {
        let state = app.app_state_mut();
        state.layout_dirty = false;
        state.node_store.get_file_mut(main).unwrap().position = Pos2::new(0.0, 0.0);
        state.node_store.get_file_mut(util).unwrap().position = Pos2::new(2400.0, 0.0);
        // Level with the wire, wherever the cards put it in the two files.
        let wire_y = before.iter().map(|(p, _, _)| state.viewport.screen_to_world(p[0]).y).fold(f32::INFINITY, f32::min);
        state.node_store.get_file_mut(middle).unwrap().position = Pos2::new(1000.0, wire_y - 40.0);
    }
    app.run();
    let (importer, exported) = (screen_rect(&app, main), screen_rect(&app, util));
    let (curves, _) = drawn_wires(&app);
    let on = |rect: egui::Rect, at: Pos2| rect.expand(25.0).contains(at);
    // A file drawn as its cards is no taller than they are: only the wire
    // level with it would run through it.
    let between = screen_rect(&app, middle).shrink(2.0);
    let through = |p: &[Pos2; 4]| (0..=32).any(|i| between.contains(spatialcoding::edges::geometry::cubic(*p, i as f32 / 32.0)));
    assert!(
        !curves.iter().any(|(p, _, _)| on(importer, p[0]) && on(exported, p[3]) && through(p)),
        "no single wire runs through the file in between: {:?}",
        curves.iter().map(|c| c.0).collect::<Vec<_>>()
    );
    assert!(curves.iter().any(|(p, _, _)| on(importer, p[0])), "a stub still leaves the importer");
    assert!(curves.iter().any(|(p, _, _)| on(exported, p[3])), "a stub still enters the dependency");
}

/// The color of a curve a fraction of the way along it, whatever way it is painted.
fn color_at(mode: &egui::epaint::ColorMode, points: &[Pos2; 4], t: f32) -> egui::Color32 {
    match mode {
        egui::epaint::ColorMode::Solid(color) => *color,
        egui::epaint::ColorMode::UV(paint) => {
            let rect = egui::Rect::from_two_pos(points[0], points[3]);
            paint(rect, Pos2::new(rect.left() + rect.width() * t, rect.center().y))
        }
    }
}

/// The arrow heads drawn this frame: open chevrons of three points.
fn drawn_arrow_heads(app: &App) -> Vec<[Pos2; 3]> {
    frame_shapes(app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Path(p) if p.points.len() == 3 && !p.closed => Some([p.points[0], p.points[1], p.points[2]]),
            _ => None,
        })
        .collect()
}

fn pointer_to(app: &mut App, at: Pos2) {
    app.input_mut().events.push(egui::Event::PointerMoved(at));
    app.run();
}

#[test]
fn the_edges_between_two_blocks_are_one_wire_that_ends_in_an_arrow_head() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    // `main.rs` reaches `util.rs` twice: `mod util;` and the call.
    let (app, main, util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    assert!(app.app_state().edge_store.all_edges().filter(|e| e.source_node == main && e.target_node == util).count() >= 2);
    let (curves, _) = drawn_wires(&app);
    assert_eq!(curves.len(), 1, "one wire for the pair of files");
    let (points, width, color) = &curves[0];
    assert_eq!(*width, 3.0, "a pixel more for the second edge");
    // At rest the web is quiet: its colors, not at full strength.
    let start = color_at(color, points, 0.0);
    assert!(start.b() > start.r() && start.a() < 255 && start.a() > 128, "{start:?}");
    // The head: its tip is the end of the wire, its arms are behind it.
    let exported = screen_rect(&app, util);
    let heads = drawn_arrow_heads(&app);
    let head = heads.iter().find(|head| (head[1] - points[3]).length() < 0.5).expect("an arrow head at the end of the wire");
    assert!((head[1].x - exported.left()).abs() < 1.0);
    assert!(head[0].x < head[1].x && head[2].x < head[1].x && head[0].y != head[2].y);
}

#[test]
fn a_selected_file_names_where_its_bridge_and_its_wire_out_of_view_go() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let labels = |app: &App| -> Vec<String> {
        frame_shapes(app)
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.job.text.contains('\u{2192}') => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    };
    let fx = fixture();
    // A bridge: the files are more than a canvas and a half apart.
    let (mut app, main, _util) = two_files_at(&fx, CanvasMode::Package, 0.4, 6000.0, true);
    let importer = app.node_position(main);
    app.show_at(importer, Pos2::new(400.0, 300.0));
    assert!(labels(&app).is_empty(), "nothing is named at rest");
    app.app_state_mut().selection.select(main);
    app.run();
    let (curves, _) = drawn_wires(&app);
    assert_eq!(curves.len(), 2, "a bridge is drawn as its two ends");
    assert!(labels(&app).iter().any(|s| s.starts_with('\u{2192}') && s.contains("util.rs")), "{:?}", labels(&app));

    // Pointing at one of its ends shows the hidden middle, dashed.
    let dashes = |app: &App| {
        frame_shapes(app)
            .iter()
            .filter(|shape| match shape {
                egui::Shape::Path(path) => path.points.len() == 2 && !path.closed,
                egui::Shape::LineSegment { .. } => true,
                _ => false,
            })
            .count()
    };
    let before = dashes(&app);
    let on_stub = spatialcoding::edges::geometry::cubic(curves[0].0, 0.5);
    pointer_to(&mut app, on_stub);
    assert!(dashes(&app) > before + 10, "{} dashes, {before} before", dashes(&app));

    // A direct wire whose target is out of view: named at the border.
    let (mut app, main, util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    app.app_state_mut().selection.select(main);
    let importer = app.node_position(main);
    app.show_at(importer, Pos2::new(1000.0, 300.0));
    let canvas = app.app_state().canvas_rect;
    assert!(screen_rect(&app, util).left() > canvas.right(), "the dependency is out of view");
    let named = labels(&app);
    assert!(named.iter().any(|s| s.starts_with('\u{2192}') && s.contains("util.rs")), "{named:?}");
}

#[test]
fn wires_that_leave_the_same_card_are_spread_along_its_side() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, _util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    // A second file `main.rs` uses, below the first.
    let other = app.open(&fx.path("web/a.ts"));
    {
        let state = app.app_state_mut();
        state.node_store.get_file_mut(other).unwrap().position = Pos2::new(1100.0, 500.0);
        state.edge_store.add(main, other, None);
        state.layout_dirty = false;
    }
    app.run();
    let importer = screen_rect(&app, main);
    let (curves, _) = drawn_wires(&app);
    let mut starts: Vec<f32> = curves.iter().filter(|(p, _, _)| (p[0].x - importer.right()).abs() < 1.0).map(|(p, _, _)| p[0].y).collect();
    starts.sort_by(f32::total_cmp);
    assert_eq!(starts.len(), 2, "{curves:?}");
    assert!((starts[1] - starts[0] - 6.0).abs() < 0.5, "6 px apart on the side: {starts:?}");
    // The upper wire goes to the upper file: they do not cross on the way out.
    let ends = |y: f32| curves.iter().find(|(p, _, _)| p[0].y == y).unwrap().0[3].y;
    assert!(ends(starts[0]) < ends(starts[1]));
}

#[test]
fn pointing_at_a_wire_lights_it_and_says_what_it_joins_and_a_click_selects_both_files() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    let (curves, _) = drawn_wires(&app);
    let on_wire = spatialcoding::edges::geometry::cubic(curves[0].0, 0.5);
    pointer_to(&mut app, on_wire);
    let (curves, _) = drawn_wires(&app);
    let start = color_at(&curves[0].2, &curves[0].0, 0.0);
    assert_eq!(start.a(), 255, "the wire under the pointer is at full strength");
    assert_eq!(curves[0].1, 4.0, "and a pixel thicker");
    let shown: Vec<String> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(shown.iter().any(|s| s.contains("main.rs") && s.contains("util.rs") && s.contains("2 uses")), "{shown:?}");
    click_at(&mut app, on_wire, Modifiers::NONE);
    let mut selected = app.selected();
    selected.sort();
    let mut both = vec![main, util];
    both.sort();
    assert_eq!(selected, both);
    // Away from the wire nothing is said, and a click there clears.
    pointer_to(&mut app, on_wire + Vec2::new(0.0, 60.0));
    assert!(!frame_shapes(&app).iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.job.text.contains("2 uses"))));
}

#[test]
fn pointing_at_a_card_lights_its_wires_and_marks_which_way_they_go() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, _util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    let heads_at_rest = drawn_arrow_heads(&app).len();
    assert_eq!(heads_at_rest, 1, "only the head at the end");
    let on_card = screen_rect(&app, main).center();
    pointer_to(&mut app, on_card);
    let (curves, _) = drawn_wires(&app);
    assert_eq!(color_at(&curves[0].2, &curves[0].0, 0.0).a(), 255);
    assert!(drawn_arrow_heads(&app).len() > heads_at_rest + 3, "flow marks along the wire");
}

#[test]
fn selecting_a_card_veils_the_cards_that_are_not_part_of_what_it_reaches() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let mut app = app_with(&fx);
    let file = fx.path("src/cards.rs");
    std::fs::write(&file, "pub fn first() {\n    second();\n}\n\npub fn second() {}\n\npub fn third() {}\n").unwrap();
    let id = app.open(&file);
    app.app_state_mut().settings.canvas_mode = CanvasMode::Module;
    app.show_at(app.node_position(id), Pos2::new(500.0, 200.0));
    app.run();
    let veil = spatialcoding::ui::tokens::tokens().bg2.gamma_multiply(spatialcoding::canvas::card_style::VEIL_ALPHA);
    let veils = |app: &App| {
        frame_shapes(app)
            .iter()
            .filter(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.fill == veil))
            .count()
    };
    assert_eq!(veils(&app), 0, "nothing is veiled with nothing selected");
    let title = painted_token_rect(&app, "third", app.app_state().canvas_rect);
    click_at_stepping(&mut app, title.center(), Modifiers::NONE);
    app.step();
    assert_eq!(veils(&app), 2, "the two other functions are veiled");
}

#[test]
fn the_legend_of_the_levels_opens_from_the_canvas_and_is_not_shown_at_classic() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, _main, _util) = two_files_at(&fx, CanvasMode::Module, 0.65, 900.0, true);
    assert!(app.query_by_label("Traced path").is_none(), "closed at first");
    app.get_by_label("Legend").click();
    app.run();
    assert!(app.app_state().legend_open);
    for label in ["WIRES", "CONSTRUCTS", "Traced path", "struct", "trait"] {
        assert!(app.query_by_label(label).is_some(), "{label}");
    }
    assert!(app.query_by_label_contains("Cycle").is_some());
    app.get_by_label("Hide legend").click();
    app.run();
    assert!(!app.app_state().legend_open);
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Classic, None);
    app.run();
    assert!(app.query_by_label("Legend").is_none());
}

#[test]
fn selecting_a_file_keeps_its_wires_and_greys_the_others() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let fx = fixture();
    let (mut app, main, util) = two_files_at(&fx, CanvasMode::Package, 0.4, 1100.0, true);
    // A second pair of files, apart from the first, with their own wire.
    let app_ts = app.open(&fx.path("web/app.ts"));
    let a_ts = app.open(&fx.path("web/a.ts"));
    app.settle_edges();
    {
        let state = app.app_state_mut();
        state.node_store.get_file_mut(app_ts).unwrap().position = Pos2::new(0.0, 900.0);
        state.node_store.get_file_mut(a_ts).unwrap().position = Pos2::new(1100.0, 900.0);
        state.selection.select(main);
    }
    app.run();
    let (importer, other) = (screen_rect(&app, main), screen_rect(&app, app_ts));
    let (curves, _) = drawn_wires(&app);
    let from_main: Vec<_> = curves.iter().filter(|(p, _, _)| (p[0].y - importer.center().y).abs() < importer.height()).collect();
    let from_app: Vec<_> = curves.iter().filter(|(p, _, _)| (p[0].y - other.center().y).abs() < other.height() && p[0].y > importer.bottom()).collect();
    assert!(!from_main.is_empty() && !from_app.is_empty(), "both pairs have a wire: {} / {}", from_main.len(), from_app.len());
    for (points, _, color) in &from_main {
        let start = color_at(color, points, 0.0);
        assert!(start.b() > start.r() + 40 && start.a() == 255, "the selection's wire is blue at full strength: {start:?}");
    }
    for (points, _, color) in &from_app {
        let start = color_at(color, points, 0.0);
        assert!(start.r().abs_diff(start.b()) < 40 && start.a() < 200, "the other wire is grey and half seen: {start:?}");
    }
    let _ = util;
}

#[test]
fn constructs_in_a_ring_are_all_cycles_even_where_the_wire_goes_forward() {
    use spatialcoding::analysis::dependencies::LineSpan;
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::edges::edge_store::{EdgeKind, NameSpan};

    let fx = fixture();
    let mut app = app_with(&fx);
    let mut ids = Vec::new();
    for (name, next) in [("ra", "rb"), ("rb", "rc"), ("rc", "ra")] {
        let path = fx.path(&format!("src/{name}.rs"));
        std::fs::write(&path, format!("pub fn f() {{ {next}::f(); }}\n")).unwrap();
        ids.push(app.open(&path));
    }
    app.settle_edges();
    {
        let state = app.app_state_mut();
        state.edge_store.clear();
        // Each file's `f` uses the next file's `f`: a ring.
        for i in 0..3 {
            state.edge_store.add_full(
                ids[i],
                ids[(i + 1) % 3],
                Some("function".into()),
                None,
                Some(LineSpan { start: 0, end: 0 }),
                Some(LineSpan { start: 0, end: 0 }),
                Some(NameSpan { line: 0, start_byte: 7, end_byte: 8 }),
                Some(NameSpan { line: 0, start_byte: 16, end_byte: 17 }),
                EdgeKind::Direct,
            );
        }
        for (i, x) in [0.0, 1000.0, 2000.0].into_iter().enumerate() {
            state.node_store.get_file_mut(ids[i]).unwrap().position = Pos2::new(x, 0.0);
        }
        state.right_panel = None;
        state.settings.canvas_mode = CanvasMode::Module;
        state.relations_stamp = None;
    }
    app.show_at(Pos2::new(1000.0, 100.0), Pos2::new(700.0, 300.0));
    app.app_state_mut().viewport.zoom_to(0.3, Pos2::new(700.0, 300.0));
    app.run();
    assert_eq!(app.app_state().relations.cycle_edges().len(), 3, "the ring is a cycle of constructs");
    let (curves, loops) = drawn_wires(&app);
    assert_eq!(loops.len(), 3, "all three wires are loops, though two of them go forward: {} curves", curves.len());
    assert!(curves.is_empty());
}

/// The fill and the stroke of the node box painted at `rect`.
fn node_box(app: &App, rect: egui::Rect) -> (egui::Color32, egui::Stroke, f32) {
    let shapes = frame_shapes(app);
    let near = |r: &egui::Rect| (r.min - rect.min).length() < 0.5 && (r.max - rect.max).length() < 0.5;
    let fill = shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Rect(r) if near(&r.rect) && r.fill.a() > 0 => Some(r.fill),
            _ => None,
        })
        .expect("the node is filled");
    let (stroke, rounding) = shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Rect(r) if near(&r.rect) && r.stroke.width > 0.0 => Some((r.stroke, f32::from(r.corner_radius.nw))),
            _ => None,
        })
        .expect("the node has a border");
    (fill, stroke, rounding)
}

#[test]
fn classic_nodes_are_square_one_pixel_boxes_on_the_reference_background() {
    use spatialcoding::canvas::semantic::CanvasMode;
    let fx = fixture();
    let mut app = app_with(&fx);
    let id = app.open(&fx.path("src/util.rs"));
    app.show_at(app.node_position(id), Pos2::new(500.0, 300.0));
    let screen = |app: &App| {
        let s = app.app_state();
        s.viewport.world_to_screen_rect(s.node_store.get_file(id).unwrap().world_rect(s.settings.node_width, s.settings.font_size))
    };
    let background = |app: &App| {
        let canvas = app.app_state().canvas_rect;
        frame_shapes(app)
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r) if r.rect == canvas => Some(r.fill),
                _ => None,
            })
            .expect("the canvas has a background")
    };
    let reference = egui::Color32::from_rgb(9, 9, 9);
    assert_eq!(background(&app), reference, "the background of v2");
    let (fill, stroke, rounding) = node_box(&app, screen(&app));
    assert_eq!(fill, reference, "a node is the color of the canvas");
    assert_eq!((stroke.width, stroke.color), (1.0, egui::Color32::from_rgb(0x36, 0x36, 0x36)));
    assert_eq!(rounding, 0.0, "square corners");

    // Selected: a wider pale blue border, still square.
    app.app_state_mut().selection.select(id);
    app.run();
    let (_, stroke, rounding) = node_box(&app, screen(&app));
    // `#AED6FF` at 50% as the reference's page composites it: over the canvas it is `#5C7084`.
    assert_eq!((stroke.width, stroke.color), (2.0, spatialcoding::canvas::look::css_rgba(0xAE, 0xD6, 0xFF, 128)));
    assert_eq!(rounding, 0.0);
    app.app_state_mut().selection.clear();

    // The levels keep the card look of their own.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Code, None);
    app.run();
    let theme = spatialcoding::ui::theme::Theme::dark();
    assert_eq!(background(&app), theme.canvas_bg);
    let (fill, stroke, rounding) = node_box(&app, screen(&app));
    assert_eq!(fill, theme.node_bg);
    assert_eq!(stroke.color, theme.node_border);
    assert!(rounding > 0.0, "a file card has round corners");
}

/// The font family and the color of the code token `token` painted on the canvas.
fn painted_token(app: &App, token: &str) -> (egui::FontFamily, egui::Color32) {
    let canvas = app.app_state().canvas_rect;
    frame_shapes(app)
        .iter()
        .find_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.job.text == token && canvas.contains(text.pos) => {
                let format = &text.galley.job.sections.first()?.format;
                is_code_family(&format.font_id.family).then(|| (format.font_id.family.clone(), format.color))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no code token {token} on the canvas"))
}

#[test]
fn classic_code_is_github_dark_in_the_classic_code_font() {
    use spatialcoding::canvas::look::CLASSIC_CODE_FAMILY;
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::highlight::palette::{SyntaxPalette, TokenClass};
    let fx = fixture();
    let path = fx.path("src/store.ts");
    std::fs::write(&path, "// note\nexport function compose(a: number) {\n  return 'x'\n}\n").unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&path);
    app.show_at(app.node_position(id), Pos2::new(500.0, 300.0));

    // Classic: GitHub Dark, in egui's own monospace.
    let classic = egui::FontFamily::Name(CLASSIC_CODE_FAMILY.into());
    assert_eq!(painted_token(&app, "export"), (classic.clone(), egui::Color32::from_rgb(0xff, 0x7b, 0x72)), "keyword");
    assert_eq!(painted_token(&app, "compose"), (classic.clone(), egui::Color32::from_rgb(0xd2, 0xa8, 0xff)), "function");
    assert_eq!(painted_token(&app, "'x'"), (classic.clone(), egui::Color32::from_rgb(0xa5, 0xd6, 0xff)), "string");
    assert_eq!(painted_token(&app, "// note"), (classic.clone(), egui::Color32::from_rgb(0x8b, 0x94, 0x9e)), "comment");
    // The line numbers are in the same font.
    let numbers = frame_shapes(&app).iter().any(|s| matches!(s, egui::Shape::Text(t)
        if t.galley.job.text == "2" && t.galley.job.sections.first().is_some_and(|s| s.format.font_id.family == classic)));
    assert!(numbers, "line numbers use the Classic code font");

    // The levels: the design's palette, in the design's monospace, and no
    // file is highlighted again for it.
    let highlighted = app.state().highlighted_files();
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Code, None);
    app.run();
    let etchpad = |class| SyntaxPalette::Etchpad.class_color(class);
    assert_eq!(painted_token(&app, "export"), (egui::FontFamily::Monospace, etchpad(TokenClass::Keyword)));
    assert_eq!(painted_token(&app, "// note"), (egui::FontFamily::Monospace, etchpad(TokenClass::Comment)));
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Classic, None);
    app.run();
    assert_eq!(painted_token(&app, "export").1, egui::Color32::from_rgb(0xff, 0x7b, 0x72));
    assert_eq!(app.state().highlighted_files(), highlighted, "switching the mode recolors without highlighting again");
}

/// A Rust file with a struct, a field, a constructor and a method, at Code.
fn anatomy_app(fx: &Fixture) -> (App, egui::Rect) {
    use spatialcoding::canvas::semantic::CanvasMode;
    let path = fx.path("src/anatomy.rs");
    std::fs::write(
        &path,
        "pub struct Circle {\n    radius: f32,\n}\n\nimpl Circle {\n    pub fn new() -> Self {\n        Circle { radius: 0.5 }\n    }\n\n    pub fn area(&self) -> f32 {\n        self.radius * 3.14\n    }\n}\n\nimpl Default for Circle {\n    fn default() -> Self {\n        Circle::new()\n    }\n}\n",
    )
    .unwrap();
    let mut app = app_with(fx);
    let id = app.open(&path);
    // Code lays the file out again as its cards: before the camera is placed.
    app.app_state_mut().settings.canvas_mode = CanvasMode::Code;
    app.run();
    app.app_state_mut().viewport.zoom = 1.0;
    app.app_state_mut().viewport.target_zoom = 1.0;
    app.show_at(app.node_position(id), Pos2::new(420.0, 60.0));
    let file = screen_rect(&app, id);
    (app, file)
}

/// The filled rectangles of `color` narrower than 8 px and taller than wide: side stripes.
fn stripes(app: &App, color: egui::Color32) -> Vec<egui::Rect> {
    frame_shapes(app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(r) if r.fill == color && r.rect.width() <= 8.0 && r.rect.height() > r.rect.width() * 2.0 => Some(r.rect),
            _ => None,
        })
        .collect()
}

#[test]
fn a_function_card_has_a_stripe_on_both_edges_a_field_on_the_left_and_a_type_none() {
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::model::Hue;
    let fx = fixture();
    let (app, file) = anatomy_app(&fx);

    // Three callables (new, area, default), each with a left and a right stripe of the same height.
    let method = stripes(&app, scope_palette(Hue::Method).border);
    assert_eq!(method.len(), 6, "{method:?}");
    // The stripes of the card of `area`: the nearest one on each side of its code.
    let area = painted_token_rect(&app, "3.14", file);
    let beside: Vec<_> = method.iter().filter(|r| r.y_range().contains(area.center().y)).collect();
    let left = beside.iter().filter(|r| r.right() <= area.left()).max_by(|a, b| a.left().total_cmp(&b.left())).expect("a stripe at its left");
    let right = beside.iter().filter(|r| r.left() >= area.right()).min_by(|a, b| a.left().total_cmp(&b.left())).expect("a stripe at its right");
    assert_eq!((left.top(), left.bottom()), (right.top(), right.bottom()), "the two edges of one card");
    let around = [left, right];

    // The field has one, wider, at its left; the struct and the impls have none.
    let field = stripes(&app, scope_palette(Hue::Field).border);
    assert_eq!(field.len(), 1, "{field:?}");
    assert!(field[0].width() > around[0].width(), "a field's stripe is the wider one");
    assert!(field[0].right() < painted_token_rect(&app, "radius", file).left());
    for hue in [Hue::Type, Hue::Impl, Hue::Trait] {
        assert!(stripes(&app, scope_palette(hue).border).is_empty(), "{hue:?} is a container");
    }
}

#[test]
fn a_constructor_is_hatched_over_its_whole_card() {
    use spatialcoding::canvas::card_style::hatch_color;
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::model::Hue;
    let fx = fixture();
    let (app, file) = anatomy_app(&fx);
    let color = hatch_color(scope_palette(Hue::Method));
    let hatch: Vec<[Pos2; 2]> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::LineSegment { points, stroke } if stroke.color == color => Some(*points),
            _ => None,
        })
        .collect();
    assert!(hatch.len() > 10, "the constructor is hatched: {}", hatch.len());
    // Every stripe runs from the top of the card to its bottom, falling to the right.
    let (top, bottom) = (hatch[0][0].y, hatch[0][1].y);
    assert!(hatch.iter().all(|[a, b]| a.y == top && b.y == bottom && b.x > a.x));
    // The card is the one of `new`: its title and its code are inside the
    // hatched span, and the card of `area`, beside or under it, is not hatched.
    let body = painted_token_rect(&app, "0.5", file);
    assert!(top < body.top() && body.bottom() < bottom, "the hatch goes under the code, not only the title");
    assert!(bottom - top > body.height() * 4.0);
    let method = spatialcoding::canvas::scope_palette::scope_palette(Hue::Method).border;
    let edges: Vec<egui::Rect> = stripes(&app, method).into_iter().filter(|r| r.y_range().contains(body.center().y)).collect();
    let card_left = edges.iter().filter(|r| r.right() <= body.left()).map(|r| r.left()).fold(f32::MIN, f32::max);
    let card_right = edges.iter().filter(|r| r.left() >= body.right()).map(|r| r.right()).fold(f32::MAX, f32::min);
    // A stripe is clipped by the card: where it crosses the card's middle row it is inside the card.
    let middle = (top + bottom) * 0.5;
    for [a, b] in &hatch {
        let x = a.x + (b.x - a.x) * (middle - a.y) / (b.y - a.y);
        assert!(x > card_left - (bottom - top) && x < card_right + (bottom - top), "{a:?} {b:?} of {card_left}..{card_right}");
    }
    let other = painted_token_rect(&app, "3.14", file);
    assert!(other.top() > bottom || other.left() > card_right, "`area` is in another card");
    // The title says constructor, and the trait impl says what it is.
    let texts: Vec<String> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(t) => Some(t.galley.job.text.clone()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "constructor"));
    assert!(texts.iter().any(|t| t == "trait impl"), "{texts:?}");
    // `impl` is also a keyword of the code: a title is in its hue's color.
    let impl_titles = frame_shapes(&app)
        .iter()
        .filter(|shape| matches!(shape, egui::Shape::Text(t)
            if t.galley.job.text == "impl" && t.galley.job.sections[0].format.color == scope_palette(Hue::Impl).color))
        .count();
    assert_eq!(impl_titles, 1, "only the inherent impl is titled impl");
}

#[test]
fn a_card_name_is_near_white_and_its_kind_keeps_the_hue() {
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::model::Hue;
    let fx = fixture();
    let (app, _file) = anatomy_app(&fx);
    let color_of = |text: &str, family: egui::FontFamily| {
        frame_shapes(&app).iter().find_map(|shape| match shape {
            egui::Shape::Text(t) if t.galley.job.text == text && t.galley.job.sections[0].format.font_id.family == family => {
                Some(t.galley.job.sections[0].format.color)
            }
            _ => None,
        })
    };
    let fg1 = spatialcoding::ui::tokens::tokens().fg1;
    assert_eq!(color_of("area", egui::FontFamily::Proportional), Some(fg1), "the name of a method");
    assert_eq!(color_of("Circle", egui::FontFamily::Proportional), Some(fg1), "the name of a type");
    assert_eq!(color_of("method", egui::FontFamily::Monospace), Some(scope_palette(Hue::Method).color));
    assert_eq!(color_of("struct", egui::FontFamily::Monospace), Some(scope_palette(Hue::Type).color));
}

#[test]
fn code_at_a_semantic_level_has_no_line_numbers() {
    use spatialcoding::canvas::semantic::CanvasMode;
    let fx = fixture();
    let (mut app, file) = anatomy_app(&fx);
    let numbers = |app: &App| {
        frame_shapes(app)
            .iter()
            .filter(|shape| matches!(shape, egui::Shape::Text(t)
                if file.expand(40.0).contains(t.pos)
                    && !t.galley.job.text.is_empty()
                    && t.galley.job.text.chars().all(|c| c.is_ascii_digit())
                    && is_code_family(&t.galley.job.sections[0].format.font_id.family)))
            .count()
    };
    assert_eq!(numbers(&app), 0, "the Code level draws no line numbers");
    // The code starts a little inside its well, where the gutter was.
    let id = *app.app_state().node_store.file_nodes.keys().next().unwrap();
    let card = app.state().card_on_screen(id, 0).expect("the card of the struct");
    let keyword = painted_token_rect(&app, "pub", card);
    assert!(keyword.left() - card.left() < 40.0, "{keyword:?} in {card:?}");
    // Classic keeps its numbers.
    app.app_state_mut().settings.canvas_mode = CanvasMode::Classic;
    app.run();
    assert!(numbers(&app) >= 10, "Classic numbers its lines: {}", numbers(&app));
}

/// Below 30% zoom the Code level drew the Classic token bars at the Classic
/// rows, over the cards. The bars are in the rows the cards give the lines.
#[test]
fn zoomed_out_code_bars_follow_the_cards() {
    use spatialcoding::highlight::palette::{SyntaxPalette, TokenClass};
    let fx = fixture();
    let (mut app, _) = anatomy_app(&fx);
    let id = *app.app_state().node_store.file_nodes.keys().next().unwrap();
    app.app_state_mut().viewport.zoom = 0.25;
    app.app_state_mut().viewport.target_zoom = 0.25;
    app.show_at(app.node_position(id), Pos2::new(420.0, 60.0));
    let file = screen_rect(&app, id);
    let keyword = SyntaxPalette::Etchpad.class_color(TokenClass::Keyword).gamma_multiply(0.4);
    let bars: Vec<egui::Rect> = frame_shapes(&app)
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(r) if r.fill == keyword && file.contains(r.rect.center()) => Some(r.rect),
            _ => None,
        })
        .collect();
    assert!(bars.len() >= 6, "keywords are drawn as bars: {}", bars.len());
    // Every bar is in a card: the struct and its two impls.
    let cards: Vec<egui::Rect> = [0, 4, 14].iter().map(|&line| app.state().card_on_screen(id, line).expect("a card")).collect();
    for bar in &bars {
        assert!(cards.iter().any(|card| card.contains(bar.center())), "the bars follow the cards: {bar:?} in {cards:?}");
    }
    // The impls use the struct: they are not all in one column.
    assert!(cards.iter().any(|card| card.left() > cards[0].right() || card.right() < cards[0].left()), "{cards:?}");
    assert!(bars.iter().all(|bar| bar.bottom() < file.bottom()));
}

/// The folder of the fixture at `rel`, and where its box is on the screen.
fn folder_box(app: &App, fx: &Fixture, rel: &str) -> (u64, egui::Rect) {
    let path = fx.path(rel);
    let state = app.app_state();
    let folder = state.node_store.folder_nodes.values().find(|f| f.path == path).unwrap_or_else(|| panic!("the folder {rel}"));
    (folder.id, state.viewport.world_to_screen_rect(folder.bounds))
}

/// Every text of the frame with the rectangle it is painted in.
fn placed_texts(app: &App) -> Vec<(String, egui::Rect)> {
    frame_shapes(app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.galley.rect.translate(text.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_directory_has_its_name_and_kind_inside_its_box_at_the_levels() {
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::model::Hue;

    let fx = fixture();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    app.open(&fx.path("src/main.rs"));
    app.open(&fx.path("src/util.rs"));
    let dir = scope_palette(Hue::Directory);
    for level in [CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
        spatialcoding::workspace::set_detail_level(app.app_state_mut(), level, None);
        app.settle_relations();
        app.run();
        let corner = app.app_state().node_store.folder_nodes.values().find(|f| f.path == fx.path("src")).unwrap().bounds.min;
        app.show_at(corner, Pos2::new(420.0, 260.0));
        let (_, rect) = folder_box(&app, &fx, "src");
        let texts = placed_texts(&app);
        // The name ends in a slash and the kind is written beside it, both inside the box.
        for wanted in ["src/", "directory"] {
            let at = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{level:?}: `{wanted}` is written: {texts:?}")).1;
            // (The line box of a text is a pixel or two taller than its letters.)
            assert!(rect.expand(2.0).contains_rect(at), "{level:?}: `{wanted}` at {at:?} is inside the box {rect:?}");
            assert!(at.top() < rect.top() + rect.height() * 0.5, "{level:?}: at the top of the box");
        }
        assert!(!texts.iter().any(|(text, at)| text == "src" && at.bottom() <= rect.top()), "{level:?}: no name above the box");
        // The content is on the well of the directory recipe and the title on a band of its fill.
        let shapes = frame_shapes(&app);
        let near = |a: egui::Pos2, b: egui::Pos2| (a - b).length() < 0.5;
        assert!(
            shapes.iter().any(|shape| matches!(shape, egui::Shape::Rect(r) if r.fill == dir.well && near(r.rect.min, rect.min) && near(r.rect.max, rect.max))),
            "{level:?}: the box is filled with the well"
        );
        let band = shapes.iter().find_map(|shape| match shape {
            egui::Shape::Rect(r) if r.fill == dir.bg && near(r.rect.min, rect.min) => Some(r.rect),
            _ => None,
        });
        let band = band.unwrap_or_else(|| panic!("{level:?}: a title band at the top of the box"));
        assert!((band.width() - rect.width()).abs() < 0.5 && band.height() < rect.height() * 0.5, "{level:?}: {band:?} in {rect:?}");
        assert!(band.height() >= 10.0, "{level:?}: tall enough for a label");
    }
}

#[test]
fn architecture_shows_nested_directories_and_uniform_file_ghosts() {
    use spatialcoding::canvas::ghosts::FILE_GHOST_HEIGHT;
    use spatialcoding::canvas::scope_palette::scope_palette;
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::model::Hue;

    let fx = fixture();
    let body = |lines: usize| (0..lines).map(|i| format!("pub fn f{i}() {{}}\n")).collect::<String>();
    std::fs::create_dir_all(fx.path("nested/deep/inner")).unwrap();
    std::fs::write(fx.path("nested/deep/inner/leaf.rs"), body(40)).unwrap();
    std::fs::write(fx.path("nested/deep/long.rs"), body(400)).unwrap();
    std::fs::write(fx.path("nested/top.rs"), body(12)).unwrap();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    for rel in ["nested/deep/inner/leaf.rs", "nested/deep/long.rs", "nested/top.rs"] {
        app.open(&fx.path(rel));
    }
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), CanvasMode::Architecture, None);
    app.settle_relations();
    app.run();
    let corner = app.app_state().node_store.folder_nodes.values().find(|f| f.path == fx.path("nested")).unwrap().bounds.min;
    app.show_at(corner, Pos2::new(300.0, 120.0));
    let zoom = app.app_state().viewport.zoom;

    // The top folder is a card titled inside, and so is each directory in it.
    let texts = placed_texts(&app);
    for (rel, title) in [("nested", "nested/"), ("nested/deep", "deep/"), ("nested/deep/inner", "inner/")] {
        let (_, rect) = folder_box(&app, &fx, rel);
        let at = texts.iter().find(|(text, _)| text == title).unwrap_or_else(|| panic!("`{title}` is written: {texts:?}")).1;
        assert!(rect.expand(1.0).contains_rect(at), "`{title}` at {at:?} is inside {rect:?}");
    }
    assert!(texts.iter().any(|(text, _)| text == "3 files"), "the card counts its files: {texts:?}");
    let (_, outer) = folder_box(&app, &fx, "nested");
    let (_, deep) = folder_box(&app, &fx, "nested/deep");
    let (_, inner) = folder_box(&app, &fx, "nested/deep/inner");
    assert!(outer.contains_rect(deep) && deep.contains_rect(inner), "boxes nest: {outer:?} {deep:?} {inner:?}");
    let dir = scope_palette(Hue::Directory);
    let shapes = frame_shapes(&app);
    let near = |a: egui::Pos2, b: egui::Pos2| (a - b).length() < 0.5;
    for (name, rect) in [("deep", deep), ("inner", inner)] {
        assert!(
            shapes.iter().any(|shape| matches!(shape, egui::Shape::Rect(r) if r.stroke.color == dir.border && near(r.rect.min, rect.min) && near(r.rect.max, rect.max))),
            "{name} is outlined at its own box"
        );
    }

    // A ghost for each file, all of one height whatever the file's length.
    let file = scope_palette(Hue::File);
    let ghosts: Vec<egui::Rect> = shapes
        .iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(r) if r.fill == file.bg => Some(r.rect),
            _ => None,
        })
        .collect();
    assert_eq!(ghosts.len(), 3, "{ghosts:?}");
    for ghost in &ghosts {
        assert!((ghost.height() - FILE_GHOST_HEIGHT * zoom).abs() < 0.01, "{ghost:?} at zoom {zoom}");
        assert!(outer.contains_rect(*ghost));
    }
    for name in ["leaf.rs", "long.rs", "top.rs"] {
        assert!(texts.iter().any(|(text, at)| text == name && ghosts.iter().any(|ghost| ghost.expand(3.0).contains_rect(*at))), "`{name}` is written in its ghost");
    }
}

/// Where a file node is on the screen.
fn file_rect(app: &App, id: u64) -> egui::Rect {
    let s = app.app_state();
    s.viewport.world_to_screen_rect(s.node_store.get_file(id).unwrap().world_rect(s.settings.node_width, s.settings.font_size))
}

/// Where the name of a file is painted, with its font.
fn file_name_text(app: &App, name: &str) -> Vec<(egui::Rect, egui::FontId, egui::Color32)> {
    frame_shapes(app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Text(text) if text.galley.job.text == name => {
                let format = &text.galley.job.sections[0].format;
                let color = if format.color == egui::Color32::PLACEHOLDER { text.fallback_color } else { format.color };
                Some((text.visual_bounding_rect(), format.font_id.clone(), color))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_classic_file_name_sits_in_the_top_strip_zoomed_in_and_above_the_border_zoomed_out() {
    use spatialcoding::canvas::classic::{FILE_NAME, FILE_NAME_PX};

    let fx = fixture();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    let id = app.open(&fx.path("src/main.rs"));
    let top_at = |app: &mut App, zoom: f32| {
        {
            let s = app.app_state_mut();
            s.viewport.zoom = zoom;
            s.viewport.target_zoom = zoom;
        }
        let position = app.node_position(id);
        app.show_at(position, Pos2::new(500.0, 300.0));
        let names = file_name_text(app, "main.rs");
        assert_eq!(names.len(), 1, "one name at zoom {zoom}: {names:?}");
        let (rect, font, color) = names[0].clone();
        assert_eq!(font, egui::FontId::proportional(FILE_NAME_PX), "the same size at zoom {zoom}");
        assert_eq!(color, FILE_NAME, "zoom {zoom}");
        (rect, file_rect(app, id))
    };
    // Zoomed in, the letters are inside the strip the node keeps free above its code.
    for zoom in [1.0, 0.6] {
        let (name, node) = top_at(&mut app, zoom);
        let strip = egui::Rect::from_min_max(node.min, egui::pos2(node.right(), node.top() + 20.0 * zoom));
        assert!(strip.expand(0.5).contains_rect(name), "zoom {zoom}: {name:?} in {strip:?}");
        assert!((name.center().x - node.center().x).abs() < 1.0, "centered");
    }
    // Zoomed out, the strip is thinner than the letters: the name rises above the border.
    let (name, node) = top_at(&mut app, 0.13);
    assert!(name.top() < node.top() && name.center().y < node.top(), "{name:?} over {node:?}");
    assert!(name.bottom() <= node.top() + 20.0 * 0.13 + 0.5, "it still ends at the bottom of the strip");
}

#[test]
fn the_classic_file_name_is_not_shrunk_to_the_node() {
    use spatialcoding::canvas::classic::FILE_NAME_PX;

    let fx = fixture();
    let long = "a_file_with_a_rather_long_name_for_its_node.rs";
    std::fs::write(fx.path("src").join(long), "pub fn f() {}\n").unwrap();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    let id = app.open(&fx.path("src").join(long));
    {
        let s = app.app_state_mut();
        s.viewport.zoom = 0.13;
        s.viewport.target_zoom = 0.13;
    }
    let position = app.node_position(id);
    app.show_at(position, Pos2::new(500.0, 300.0));
    let node = file_rect(&app, id);
    let names = file_name_text(&app, long);
    assert_eq!(names.len(), 1, "the name is drawn in the overview: {names:?}");
    let (rect, font, _) = &names[0];
    assert_eq!(font.size, FILE_NAME_PX);
    assert!(rect.width() > node.width(), "wider than its node and not shrunk: {rect:?} over {node:?}");
    // The levels keep their header: at Code the name is in the file's title band.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), spatialcoding::canvas::semantic::CanvasMode::Code, None);
    app.run();
    let position = app.node_position(id);
    app.show_at(position, Pos2::new(300.0, 300.0));
    let node = file_rect(&app, id);
    let names = file_name_text(&app, long);
    assert!(names.iter().any(|(rect, ..)| node.expand(2.0).contains_rect(*rect)), "inside the card: {names:?} in {node:?}");
    assert!(frame_shapes(&app).iter().any(|shape| matches!(shape, egui::Shape::Text(text) if text.galley.job.text == "file")), "titled with the word file");
}

#[test]
fn the_classic_sticky_pill_is_a_small_dark_box() {
    use spatialcoding::canvas::classic::{FILE_NAME, PILL_BORDER, PILL_FILL, PILL_ROUNDING};

    let fx = fixture();
    let body: String = (1..=30).map(|i| format!("let line{i} = {i};\n")).collect();
    std::fs::write(fx.path("src/long.rs"), body).unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&fx.path("src/long.rs"));
    {
        let s = app.app_state_mut();
        s.viewport.zoom = 1.0;
        s.viewport.target_zoom = 1.0;
        s.right_panel = None;
        s.left_panel = None;
    }
    let center = app.node_center(id);
    app.show_at(center, CANVAS_SPOT);
    app.app_state_mut().viewport.offset.y -= 300.0;
    app.run();
    let canvas = app.app_state().canvas_rect;
    let shapes = frame_shapes(&app);
    let pill = shapes.iter().find_map(|shape| match shape {
        egui::Shape::Rect(rect) if rect.fill == PILL_FILL => Some(rect.clone()),
        _ => None,
    });
    let pill = pill.expect("a pill with the near-black fill");
    assert!(pill.rect.top() >= canvas.top() && pill.rect.bottom() < canvas.top() + 40.0, "at the top of the canvas: {:?}", pill.rect);
    assert_eq!(pill.corner_radius, egui::CornerRadius::same(PILL_ROUNDING as u8), "a small radius, not a capsule");
    assert!(
        shapes.iter().any(|shape| matches!(shape, egui::Shape::Rect(rect) if rect.rect == pill.rect && rect.stroke.color == PILL_BORDER && rect.stroke.width == 1.0)),
        "with a dark 1 px border"
    );
    let names = file_name_text(&app, "long.rs");
    assert!(names.iter().any(|(rect, _, color)| pill.rect.contains_rect(*rect) && *color == FILE_NAME), "{names:?}");
}

/// The rectangles of the frame filled with `fill`.
fn filled_with(app: &App, fill: egui::Color32) -> Vec<egui::Rect> {
    frame_shapes(app)
        .into_iter()
        .filter_map(|shape| match shape {
            egui::Shape::Rect(rect) if rect.fill == fill => Some(rect.rect),
            _ => None,
        })
        .collect()
}

fn move_pointer(app: &mut App, to: Pos2) {
    app.input_mut().events.push(egui::Event::PointerMoved(to));
    app.run();
}

#[test]
fn hovering_an_identifier_marks_the_token_without_asking_the_server() {
    use spatialcoding::canvas::classic::{hover_band, hover_token};

    let fx = fixture();
    // A line long enough for a guessed column width to drift by its end.
    let line = "    let total = alpha_value + beta_value * gamma_value - delta_value + zeta_value;";
    std::fs::write(fx.path("src/hover.rs"), format!("pub fn sum(alpha_value: u32) -> u32 {{\n{line}\n    total\n}}\n")).unwrap();
    let mut app = app_with(&fx);
    let id = app.open(&fx.path("src/hover.rs"));
    {
        let s = app.app_state_mut();
        s.right_panel = None;
        s.left_panel = None;
    }
    assert!(!app.app_state().settings.lsp.query_on_hover, "Query On Hover is off by default");
    for zoom in [1.0, 0.73, 0.41] {
        {
            let s = app.app_state_mut();
            s.viewport.zoom = zoom;
            s.viewport.target_zoom = zoom;
        }
        let position = app.node_position(id);
        app.show_at(position, Pos2::new(260.0, 200.0));
        let canvas = app.app_state().canvas_rect;
        for token in ["total", "gamma_value", "zeta_value"] {
            let painted = painted_token_rect(&app, token, canvas);
            move_pointer(&mut app, painted.center());
            let marks = filled_with(&app, hover_token());
            assert_eq!(marks.len(), 1, "zoom {zoom}, {token}: {marks:?}");
            let mark = marks[0];
            // The mark is on the letters as painted, not a column away.
            assert!((mark.left() - painted.left()).abs() < 0.6 && (mark.right() - painted.right()).abs() < 0.6, "zoom {zoom}, {token}: {mark:?} over {painted:?}");
            let bands = filled_with(&app, hover_band());
            assert_eq!(bands.len(), 1, "one band: {bands:?}");
            assert!(bands[0].contains(painted.center()) && bands[0].width() > mark.width() * 3.0, "the band is the whole row: {:?}", bands[0]);
            assert!((bands[0].top() - mark.top()).abs() < 0.01 && (bands[0].bottom() - mark.bottom()).abs() < 0.01, "the mark is as tall as the row");
        }
        // Between two words the row keeps its band and no word is marked.
        let total = painted_token_rect(&app, "total", canvas);
        move_pointer(&mut app, Pos2::new(total.left() - total.width() / 5.0 * 0.5, total.center().y));
        assert!(filled_with(&app, hover_token()).is_empty(), "zoom {zoom}: a space is not a token");
        assert_eq!(filled_with(&app, hover_band()).len(), 1);
    }
    // Nothing was asked of a language server: no pin and no preview.
    assert!(app.app_state().lsp.pins.pins().is_empty());
    assert_eq!(app.app_state().lsp.pins.len(), 0);

    // At a semantic level the row keeps its own band and no word is marked.
    spatialcoding::workspace::set_detail_level(app.app_state_mut(), spatialcoding::canvas::semantic::CanvasMode::Code, None);
    app.settle_relations();
    app.run();
    let position = app.node_position(id);
    app.show_at(position, Pos2::new(260.0, 200.0));
    let painted = painted_token_rect(&app, "gamma_value", app.app_state().canvas_rect);
    move_pointer(&mut app, painted.center());
    assert!(filled_with(&app, hover_token()).is_empty() && filled_with(&app, hover_band()).is_empty());
}

#[test]
fn classic_bars_are_two_world_pixels_shorter_than_the_line() {
    use spatialcoding::nodes::file_node::line_height;

    let fx = fixture();
    let mut app = app_with(&fx);
    app.app_state_mut().left_panel = None;
    let id = app.open(&fx.path("src/main.rs"));
    let font = app.app_state().settings.font_size;
    // 0.25 has a bar per token, 0.13 one per line: the same rule for both.
    for zoom in [0.25_f32, 0.13] {
        {
            let s = app.app_state_mut();
            s.viewport.zoom = zoom;
            s.viewport.target_zoom = zoom;
        }
        let position = app.node_position(id);
        app.show_at(position, Pos2::new(400.0, 200.0));
        let node = file_rect(&app, id);
        // A bar is a syntax color at the reference's alpha of .4 (102 of 255).
        let bars: Vec<egui::Rect> = frame_shapes(&app)
            .into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill.a() == 102 && node.contains_rect(rect.rect) => Some(rect.rect),
                _ => None,
            })
            .collect();
        assert!(bars.len() >= 3, "zoom {zoom}: {bars:?}");
        let line = line_height(font) * zoom;
        let wanted = line - 2.0 * zoom;
        assert!(wanted > 1.0, "the rule, not the one pixel floor, at zoom {zoom}");
        for bar in &bars {
            assert!((bar.height() - wanted).abs() < 0.01, "zoom {zoom}: a bar of {} in a line of {line}, wanted {wanted}", bar.height());
        }
    }
}

#[test]
fn the_middle_of_a_bridge_shows_as_the_pointer_nears_it() {
    use spatialcoding::canvas::semantic::CanvasMode;
    use spatialcoding::edges::wires::{BRIDGE_MIDDLE_ALPHA, DENSE_STROKE_PX};

    let fx = fixture();
    let (mut app, ..) = two_files_at(&fx, CanvasMode::Module, 0.6, 6000.0, true);
    let canvas = app.app_state().canvas_rect;
    // The dashes of the hidden middle: short segments at the dense width, with their opacity.
    let dashes = |app: &App| -> Vec<u8> {
        frame_shapes(app)
            .into_iter()
            .filter_map(|shape| match shape {
                egui::Shape::LineSegment { points, stroke } if stroke.width == DENSE_STROKE_PX && (points[1] - points[0]).length() < 8.0 => Some(stroke.color.a()),
                _ => None,
            })
            .collect()
    };
    assert!(dashes(&app).is_empty(), "with the pointer away only the two ends are drawn");
    // Where the first end stops and the hidden middle starts.
    // The first end is the stub that leaves the importer, on the left; bring
    // the point where it stops to the middle of the canvas.
    let first_end = |app: &App| {
        let (curves, _) = drawn_wires(app);
        curves.iter().map(|(points, _, _)| *points).min_by(|a, b| a[0].x.total_cmp(&b[0].x)).expect("a stub")[3]
    };
    let world = app.app_state().viewport.screen_to_world(first_end(&app));
    app.show_at(world, canvas.center());
    let start = first_end(&app);
    assert!((start - canvas.center()).length() < 2.0, "{start:?}");
    assert!(dashes(&app).is_empty());
    let whole = (255.0 * BRIDGE_MIDDLE_ALPHA).round() as u8;

    // 30 px beside it: half way in. The file has a second wire, a little
    // above or below, which shows less: the pointer goes the other way.
    let other = drawn_wires(&app).0.iter().map(|(points, _, _)| points[3]).filter(|end| (*end - start).length() > 2.0).min_by(|a, b| (*a - start).length().total_cmp(&(*b - start).length()));
    let away = Vec2::new(0.0, if other.is_some_and(|other| other.y > start.y) { -1.0 } else { 1.0 });
    move_pointer(&mut app, start + away * 30.0);
    let near = dashes(&app);
    assert!(!near.is_empty(), "the middle shows");
    let most = *near.iter().max().unwrap() as i32;
    assert!((most - whole as i32 / 2).abs() <= 6, "about half of {whole}: {near:?}");
    // On the end itself the wire is pointed at and its middle is whole.
    move_pointer(&mut app, start);
    let on = dashes(&app);
    assert!(on.iter().any(|alpha| (*alpha as i32 - whole as i32).abs() <= 2), "{on:?}");
    assert!(on.iter().all(|alpha| *alpha as i32 <= whole as i32 + 2), "{on:?}");
    // 100 px away it is gone again.
    move_pointer(&mut app, start + away * 100.0);
    assert!(dashes(&app).is_empty());
}
