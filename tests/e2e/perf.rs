//! Frame-time measurement on a large project (TASK-62): opens every file of
//! this repository on the canvas and times the frames at overview, L2 and L1
//! zoom. Ignored by default; run it in release mode:
//!
//! `cargo test --release --test e2e perf -- --ignored --nocapture`

use std::path::Path;
use std::time::{Duration, Instant};

use spatialcoding::analysis::dependencies::LineSpan;
use spatialcoding::analysis::lsp::manager::{Launcher, LspManager, ServerStatus};
use spatialcoding::edges::edge_store::{EdgeKind, NameSpan};

use crate::common::{app, AppExt};

const FRAMES: u32 = 10;

fn ms_per_frame(harness: &mut crate::common::App, zoom: f32) -> f64 {
    {
        let vp = &mut harness.app_state_mut().viewport;
        vp.zoom = zoom;
        vp.target_zoom = zoom;
    }
    // One warm-up frame: highlighting and CST caches fill here.
    harness.step();
    let start = Instant::now();
    for _ in 0..FRAMES {
        harness.step();
    }
    start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES)
}

/// Three edges out of every file, to files a few steps away in id order, from
/// a name on line 0 to a name on line 1: about as many as a real project has.
fn add_synthetic_edges(state: &mut spatialcoding::state::AppState) {
    let mut ids: Vec<u64> = state.node_store.file_nodes.keys().copied().collect();
    ids.sort_unstable();
    state.edge_store.clear();
    for (i, &src) in ids.iter().enumerate() {
        for step in [1, 7, 31] {
            let tgt = ids[(i + step) % ids.len()];
            if tgt == src {
                continue;
            }
            let name = |line| {
                Some(NameSpan {
                    line,
                    start_byte: 0,
                    end_byte: 2,
                })
            };
            state.edge_store.add_full(
                src,
                tgt,
                Some("synthetic".into()),
                None,
                Some(LineSpan { start: 0, end: 0 }),
                Some(LineSpan { start: 1, end: 1 }),
                name(1),
                name(0),
                EdgeKind::Direct,
            );
        }
    }
}

/// Time of the per-frame pieces the canvas runs, one call each.
fn breakdown(state: &mut spatialcoding::state::AppState) {
    use spatialcoding::edges::ports::collect_ports;
    let time = |label: &str, f: &mut dyn FnMut()| {
        let start = Instant::now();
        f();
        println!(
            "  {label:<28} {:8.2} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
    };
    let (w, f) = (state.settings.node_width, state.settings.font_size);
    let pad = state.layout_settings.folder_padding;
    time("update_folder_bounds", &mut || {
        state.node_store.update_folder_bounds(w, f, pad)
    });
    time("hidden_folders", &mut || {
        drop(state.node_store.hidden_folders())
    });
    time("layout_hidden_folders", &mut || {
        drop(state.node_store.layout_hidden_folders())
    });
    time("zoom_collapsed", &mut || {
        drop(spatialcoding::folder_actions::zoom_collapsed(state, 0.02))
    });
    time("folder_view", &mut || {
        drop(spatialcoding::folder_actions::folder_view(state))
    });
    time("is_file_hidden x all files", &mut || {
        let ids: Vec<u64> = state.node_store.file_nodes.keys().copied().collect();
        for id in ids {
            let _ = state.node_store.is_file_hidden(id);
        }
    });
    time("collect_ports", &mut || {
        drop(collect_ports(
            &state.edge_store,
            &state.node_store,
            &state.edge_style,
            &state.selection,
            w,
            f,
        ))
    });
    time("collapse_proxies", &mut || {
        drop(state.node_store.collapse_proxies())
    });
    time("ignore_set (follow_disk)", &mut || drop(state.ignore_set()));
    time("Snapshot::mark", &mut || {
        let _ = spatialcoding::undo::Snapshot::mark(state);
    });
    time("Snapshot::capture", &mut || {
        drop(spatialcoding::undo::Snapshot::capture(state))
    });
}

#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn frame_time_with_the_whole_repository_open() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    // No language server: the real indexing is slow and unrelated to drawing.
    // The edges are synthetic, see `add_synthetic_edges`.
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root);
    harness.run();
    let opened = Instant::now();
    spatialcoding::workspace::open_all_files(harness.app_state_mut());
    harness.step();
    add_synthetic_edges(harness.app_state_mut());
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    harness.step();
    let state = harness.app_state();
    println!(
        "opened {} files, {} folders, {} edges in {:.0} ms",
        state.node_store.file_nodes.len(),
        state.node_store.folder_nodes.len(),
        state.edge_store.all_edges().count(),
        opened.elapsed().as_secs_f64() * 1000.0,
    );
    // Let asynchronous failures settle before measuring steady rendering.
    for _ in 0..80 {
        harness.step();
    }
    breakdown(harness.app_state_mut());
    for (label, zoom) in [
        ("overview (L5)", 0.005),
        ("L4", 0.02),
        ("L3", 0.06),
        ("L2", 0.2),
        ("L1", 0.6),
    ] {
        println!(
            "{label:>14}: {:7.2} ms/frame",
            ms_per_frame(&mut harness, zoom)
        );
    }
}

/// Opens this repository on the canvas (no language server, synthetic edges)
/// and times what the other tests skip: the cold open, the first frame with
/// cold highlight/CST caches, a continuous zoom sweep through the levels that
/// draw text, and the tessellation of a text frame (TASK-83).
///
/// `cargo test --release --test e2e perf::open_and_zoom -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn open_and_zoom_sweep_with_the_whole_repository() {
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root);
    harness.run();
    let set_zoom = |harness: &mut crate::common::App, zoom: f32| {
        harness
            .app_state_mut()
            .viewport
            .zoom_to(zoom, crate::common::CANVAS_SPOT);
    };
    set_zoom(&mut harness, 0.6);

    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    // The pieces of the open, to see where its time goes.
    {
        let state = harness.app_state();
        let dir = state.loaded_dir.clone().unwrap();
        let start = Instant::now();
        let tree = spatialcoding::fs::loader::load_directory_filtered(
            &dir,
            &dir,
            state.settings.show_dot_folders,
            &state.ignore_set(),
        )
        .unwrap();
        println!("  load_directory_filtered:   {:.1} ms", ms(start));
        let mut paths = Vec::new();
        fn walk(node: &spatialcoding::fs::tree::TreeNode, out: &mut Vec<std::path::PathBuf>) {
            match node {
                spatialcoding::fs::tree::TreeNode::File { path, .. } => out.push(path.clone()),
                spatialcoding::fs::tree::TreeNode::Dir { children, .. } => {
                    children.iter().for_each(|c| walk(c, out));
                }
            }
        }
        walk(&tree, &mut paths);
        let start = Instant::now();
        for path in &paths {
            let _ = spatialcoding::fs::loader::read_file_content(path);
        }
        println!(
            "  read {} files:           {:.1} ms",
            paths.len(),
            ms(start)
        );
    }
    let start = Instant::now();
    let opened = spatialcoding::workspace::open_all_files(harness.app_state_mut()).len();
    println!("open_all_files: {opened} files in {:.1} ms", ms(start));
    let start = Instant::now();
    spatialcoding::workspace::rebuild_edges(harness.app_state_mut());
    println!("  rebuild_edges alone:       {:.1} ms", ms(start));
    let start = Instant::now();
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    println!("  apply layout, static edges: {:.1} ms", ms(start));
    add_synthetic_edges(harness.app_state_mut());
    let start = Instant::now();
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    println!("  apply layout, synthetic edges: {:.1} ms", ms(start));
    // Centre the view on the middle file so the sweep always has nodes in sight.
    {
        let state = harness.app_state_mut();
        let (w, f) = (state.settings.node_width, state.settings.font_size);
        let mut ids: Vec<u64> = state.node_store.file_nodes.keys().copied().collect();
        ids.sort_unstable();
        let middle = state.node_store.file_nodes[&ids[ids.len() / 2]].world_rect(w, f);
        let spot = crate::common::CANVAS_SPOT;
        let zoom = state.viewport.zoom;
        state.viewport.offset = egui::vec2(
            spot.x / zoom - middle.center().x,
            spot.y / zoom - middle.center().y,
        );
    }
    // Zoomed out to L2 the screen holds many files, none of them colored yet.
    set_zoom(&mut harness, 0.12);
    let start = Instant::now();
    harness.step();
    println!("first frame at L2 (many cold files): {:.1} ms", ms(start));
    set_zoom(&mut harness, 0.6);
    let start = Instant::now();
    harness.step();
    println!("first frame at L1 (cold highlight):  {:.1} ms", ms(start));
    set_zoom(&mut harness, 0.06);
    let start = Instant::now();
    harness.step();
    println!("first frame at L3 (cold CST tint):   {:.1} ms", ms(start));
    for _ in 0..80 {
        harness.step();
    }

    // Zoom 1.0 -> 0.25 -> 1.0 around the middle of the screen, 2 % a frame.
    // Frames at L1 draw text; the ones below 0.3 draw bars.
    let (mut text, mut bars) = (Vec::new(), Vec::new());
    let mut zoom = 1.0_f32;
    let mut factor = 0.98_f32;
    set_zoom(&mut harness, zoom);
    for _ in 0..140 {
        zoom *= factor;
        if zoom < 0.25 {
            factor = 1.0 / 0.98;
        }
        set_zoom(&mut harness, zoom);
        let frame = Instant::now();
        harness.step();
        let took = frame.elapsed();
        if took > Duration::from_millis(30) {
            println!(
                "  slow frame {:.1} ms at zoom {zoom:.3}",
                took.as_secs_f64() * 1000.0
            );
        }
        if zoom >= 0.3 {
            text.push(took)
        } else {
            bars.push(took)
        }
    }
    report_frames("zoom sweep, text (L1)", text);
    report_frames("zoom sweep, bars (L2)", bars);
    // The same levels with the zoom held still.
    for (label, zoom) in [
        ("still, text (zoom 0.6)", 0.6),
        ("still, text (zoom 0.35)", 0.35),
        ("still, bars (zoom 0.2)", 0.2),
    ] {
        set_zoom(&mut harness, zoom);
        harness.step();
        let samples = (0..60)
            .map(|_| {
                let frame = Instant::now();
                harness.step();
                frame.elapsed()
            })
            .collect();
        report_frames(label, samples);
    }
    let ctx = harness.ctx.clone();
    let galleys = ctx.fonts(|f| f.num_galleys_in_cache());
    let [atlas_w, atlas_h] = ctx.fonts(|f| f.font_image_size());
    println!("galleys in cache after the sweep: {galleys}, font atlas {atlas_w}x{atlas_h}");

    // Tessellation of a frame that draws text.
    set_zoom(&mut harness, 0.6);
    harness.step();
    let shapes = harness.output().shapes.clone();
    let count = shapes.len();
    let start = Instant::now();
    let primitives = ctx.tessellate(shapes, 1.0);
    println!(
        "tessellate at L1: {count} shapes -> {} primitives in {:.2} ms",
        primitives.len(),
        ms(start),
    );
}

/// The same Cargo project for both servers. Most symbols have no cross-file
/// references; one in four files calls a function in the next file.
fn indexing_fixture(root: &Path) {
    indexing_fixture_of(root, 16, 20);
}

/// `groups` modules of `files_per_group` files each.
#[allow(non_snake_case)]
pub fn indexing_fixture_of(root: &Path, GROUPS: usize, FILES_PER_GROUP: usize) {
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"canvas-perf\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let src = root.join("src");
    std::fs::create_dir(&src).unwrap();
    let mut lib = String::new();
    for group in 0..GROUPS {
        let module = format!("group_{group}");
        lib.push_str(&format!("mod {module};\n"));
        let dir = src.join(module);
        std::fs::create_dir(&dir).unwrap();
        let mut modules = String::new();
        for file in 0..FILES_PER_GROUP {
            modules.push_str(&format!("mod file_{file};\n"));
            let id = group * FILES_PER_GROUP + file;
            let use_next = if file % 4 == 0 {
                format!("    super::file_{}::item_{}();\n", file + 1, id + 1)
            } else {
                String::new()
            };
            let text = format!("pub fn item_{id}() {{\n{use_next}}}\nfn private_{id}() {{}}\n");
            std::fs::write(dir.join(format!("file_{file}.rs")), text).unwrap();
        }
        std::fs::write(dir.join("mod.rs"), modules).unwrap();
    }
    std::fs::write(src.join("lib.rs"), lib).unwrap();
}

fn report_frames(label: &str, mut samples: Vec<Duration>) {
    samples.sort_unstable();
    let ms = |sample: Duration| sample.as_secs_f64() * 1000.0;
    let percentile = |p: usize| ms(samples[(samples.len() * p).div_ceil(100) - 1]);
    println!(
        "{label}: {} frames, p50 {:.2} ms, p95 {:.2} ms, p99 {:.2} ms, max {:.2} ms",
        samples.len(),
        percentile(50),
        percentile(95),
        percentile(99),
        ms(*samples.last().unwrap()),
    );
}

fn measure_indexing(real: bool) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    indexing_fixture(&root);
    let mut harness = app();
    if real {
        harness.app_state_mut().lsp.manager = LspManager::default();
    }
    // Every answer is applied as it comes: that is what is measured.
    harness.app_state_mut().settings.lsp.wait_for_indexing = false;
    // A semantic level, where the relations between constructs are kept up.
    harness.app_state_mut().settings.canvas_mode =
        spatialcoding::canvas::semantic::CanvasMode::Module;
    harness.state_mut().open_folder(root);
    harness.run();
    {
        let vp = &mut harness.app_state_mut().viewport;
        vp.zoom = 0.02;
        vp.target_zoom = vp.zoom;
    }
    let start = Instant::now();
    let opened = spatialcoding::workspace::open_all_files(harness.app_state_mut()).len();
    println!(
        "opened {opened} files in {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );

    let frame_interval = Duration::from_secs_f64(1.0 / 60.0);
    let mut frames = Vec::new();
    // The parts that ran on the UI thread while indexing: total, runs, worst frame.
    let mut parts: Vec<(&'static str, Duration, u32, Duration)> = Vec::new();
    spatialcoding::probe::take();
    spatialcoding::probe::enable(true);
    while harness.app_state().deps.is_waiting() {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "dependency indexing did not settle"
        );
        let frame = Instant::now();
        harness.step();
        let elapsed = frame.elapsed();
        frames.push(elapsed);
        for (name, time, runs) in spatialcoding::probe::take() {
            match parts.iter_mut().find(|part| part.0 == name) {
                Some(part) => {
                    part.1 += time;
                    part.2 += runs;
                    part.3 = part.3.max(time);
                }
                None => parts.push((name, time, runs, time)),
            }
        }
        std::thread::sleep(frame_interval.saturating_sub(elapsed));
    }
    spatialcoding::probe::enable(false);
    report_frames("indexing", frames);
    let ms = |time: Duration| time.as_secs_f64() * 1000.0;
    for name in [
        "sync_card_rows",
        "relations",
        "reach",
        "trace view",
        "apply_dependency_edges",
        "deps: open files",
        "deps: links",
        "deps: edge store",
    ] {
        if let Some((_, total, runs, worst)) = parts.iter().find(|part| part.0 == name) {
            println!(
                "  {name:<16} total {:8.2} ms over {runs} frames, worst frame {:7.2} ms",
                ms(*total),
                ms(*worst)
            );
        }
    }
    let state = harness.app_state();
    let progress = state.deps.progress(&state.lsp.manager);
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].status, Some(ServerStatus::Ready));
    assert_eq!(progress[0].done, progress[0].files);
    assert!(progress[0].error.is_none(), "{progress:?}");
    let edges = state.edge_store.all_edges().count();
    let lsp_edges = state
        .edge_store
        .all_edges()
        .filter(|edge| edge.name_span.is_some())
        .count();
    println!(
        "settled in {:.2} s with {edges} edges ({lsp_edges} with LSP definition spans)",
        start.elapsed().as_secs_f64()
    );
    assert!(
        lsp_edges >= 80,
        "expected the cross-file calls to reach the canvas"
    );

    for _ in 0..10 {
        harness.step();
    }
    report_frames(
        "steady",
        (0..100)
            .map(|_| {
                let start = Instant::now();
                harness.step();
                start.elapsed()
            })
            .collect(),
    );
}

#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn indexing_frame_time_fake_lsp() {
    measure_indexing(false);
}

#[test]
#[ignore = "timing measurement; requires rust-analyzer on PATH"]
fn indexing_frame_time_rust_analyzer() {
    measure_indexing(true);
}

/// Frame time of each semantic detail level with the whole repository open
/// (about 520 files, the middle one in view), against the plain canvas.
/// A level is chosen with `set_detail_level`, so the camera sits at the
/// level's preset zoom. Nothing asserts on the numbers.
///
/// `cargo test --release --test e2e perf::semantic_levels -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn semantic_levels_with_the_whole_repository() {
    use spatialcoding::canvas::semantic::CanvasMode;

    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root);
    harness.run();
    let opened = spatialcoding::workspace::open_all_files(harness.app_state_mut()).len();
    add_synthetic_edges(harness.app_state_mut());
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    {
        let state = harness.app_state_mut();
        let (w, f) = (state.settings.node_width, state.settings.font_size);
        let mut ids: Vec<u64> = state.node_store.file_nodes.keys().copied().collect();
        ids.sort_unstable();
        let middle = state.node_store.file_nodes[&ids[ids.len() / 2]].world_rect(w, f);
        let spot = crate::common::CANVAS_SPOT;
        state.viewport.zoom_to(0.6, spot);
        let zoom = state.viewport.zoom;
        state.viewport.offset = egui::vec2(
            spot.x / zoom - middle.center().x,
            spot.y / zoom - middle.center().y,
        );
    }
    println!("{opened} files open");
    // The relations between constructs: reading every file's constructs and
    // joining the edges (cold), then only joining the edges (warm).
    for pass in ["cold", "warm"] {
        let state = harness.app_state_mut();
        if pass == "cold" {
            state.constructs = Default::default();
        }
        state.relations_stamp = None;
        let start = Instant::now();
        spatialcoding::workspace::refresh_relations(state);
        println!(
            "relations {pass}: {} relations from {} edges, {} cycle edges, {:.1} ms",
            state.relations.len(),
            state.edge_store.len(),
            state.relations.cycle_edges().len(),
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    for level in [
        CanvasMode::Architecture,
        CanvasMode::Package,
        CanvasMode::Module,
        CanvasMode::Code,
    ] {
        spatialcoding::workspace::set_detail_level(
            harness.app_state_mut(),
            level,
            Some(crate::common::CANVAS_SPOT),
        );
        let start = Instant::now();
        harness.step();
        println!(
            "{}: first frame {:.1} ms",
            level.name(),
            start.elapsed().as_secs_f64() * 1000.0
        );
        for _ in 0..5 {
            harness.step();
        }
        let samples: Vec<Duration> = (0..60)
            .map(|_| {
                let start = Instant::now();
                harness.step();
                start.elapsed()
            })
            .collect();
        report_frames(level.name(), samples);
    }
}

/// Frame time with the trace tray open, on the whole repository (about 520
/// files, three edges out of each): the tray on a file, on the directory that
/// holds most of the code, with a caller picked, and the cost of opening it.
/// Nothing asserts on the numbers.
///
/// `cargo test --release --test e2e perf::trace_tray -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn trace_tray_with_the_whole_repository() {
    use spatialcoding::trace::{actions, Direction};

    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root.clone());
    harness.run();
    let opened = spatialcoding::workspace::open_all_files(harness.app_state_mut()).len();
    add_synthetic_edges(harness.app_state_mut());
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    {
        let state = harness.app_state_mut();
        let (w, f) = (state.settings.node_width, state.settings.font_size);
        let mut ids: Vec<u64> = state.node_store.file_nodes.keys().copied().collect();
        ids.sort_unstable();
        let middle = state.node_store.file_nodes[&ids[ids.len() / 2]].world_rect(w, f);
        let spot = crate::common::CANVAS_SPOT;
        state.viewport.zoom_to(0.6, spot);
        let zoom = state.viewport.zoom;
        state.viewport.offset = egui::vec2(
            spot.x / zoom - middle.center().x,
            spot.y / zoom - middle.center().y,
        );
    }
    println!("{opened} files open");
    // The relations are built once, as they are when any level is on.
    harness.step();
    harness.step();

    let frames = |harness: &mut crate::common::App, label: &str| {
        for _ in 0..3 {
            harness.step();
        }
        let samples: Vec<Duration> = (0..40)
            .map(|_| {
                let start = Instant::now();
                harness.step();
                start.elapsed()
            })
            .collect();
        report_frames(label, samples);
    };
    frames(&mut harness, "no tray");

    for (label, key) in [
        ("a file", "src/app.rs"),
        ("a directory", "src/ui"),
        ("the whole project", "."),
    ] {
        let start = Instant::now();
        actions::open(
            harness.app_state_mut(),
            spatialcoding::model::ConstructKey::new(key),
            Direction::Callers,
        );
        harness.step();
        println!(
            "tray on {label} ({key}): first frame {:.1} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
        frames(&mut harness, &format!("tray on {label}, callers"));
        spatialcoding::commands::run(
            harness.app_state_mut(),
            "trace:dependencies",
            &serde_json::Value::Null,
        )
        .unwrap();
        frames(&mut harness, &format!("tray on {label}, dependencies"));
        spatialcoding::commands::run(
            harness.app_state_mut(),
            "trace:nextRow",
            &serde_json::Value::Null,
        )
        .unwrap();
        frames(&mut harness, &format!("tray on {label}, a row picked"));
    }
}

/// What the tray reads past the open files, on this repository with one file
/// open: the first reading (every other file read from disk and its syntax
/// read), then the reading again after a key in the open file, after a change
/// on disk, and with nothing changed. The reading runs on the frame here, so
/// a frame's time is the reading's; in the app it runs on its own thread.
/// Nothing asserts on the numbers.
///
/// `cargo test --release --test e2e perf::trace_reach -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn trace_reach_with_one_file_open() {
    use spatialcoding::trace::{actions, Direction};

    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root.clone());
    harness.run();
    let node = spatialcoding::workspace::open_file(
        harness.app_state_mut(),
        &root.join("src/trace/mod.rs"),
    );
    harness.step();
    harness.step();
    let frame = |harness: &mut crate::common::App, label: &str| {
        let before = harness.app_state().reach.started;
        let start = Instant::now();
        harness.step();
        let state = harness.app_state();
        println!(
            "{label}: {:.1} ms, {} reading(s), {} closed files read, {} relations past the open files",
            start.elapsed().as_secs_f64() * 1000.0,
            state.reach.started - before,
            state.reach.reading().map_or(0, |reading| reading.files_read),
            state.reach.reading().map_or(0, |reading| reading.relations.len()),
        );
    };
    actions::open(
        harness.app_state_mut(),
        spatialcoding::model::ConstructKey::new("src/trace/mod.rs"),
        Direction::Callers,
    );
    frame(&mut harness, "first reading");
    frame(&mut harness, "nothing changed");
    let text = format!(
        "{}\n// a key\n",
        harness
            .app_state()
            .node_store
            .get_file(node)
            .unwrap()
            .content
    );
    harness
        .app_state_mut()
        .node_store
        .replace_content(node, text);
    frame(&mut harness, "after a key in the open file");
    let one = spatialcoding::fs::watcher::WatchBatch {
        modified: vec![root.join("src/app.rs")],
        ..Default::default()
    };
    harness.app_state_mut().reach.disk_changed_at(&one);
    frame(&mut harness, "after a change of one closed file on disk");
    harness.app_state_mut().reach.disk_changed();
    frame(&mut harness, "after a change on disk that names no file");
    let samples: Vec<Duration> = (0..40)
        .map(|_| {
            let start = Instant::now();
            harness.step();
            start.elapsed()
        })
        .collect();
    report_frames("tray on a file with the rest closed", samples);
}

/// The tray open while a language server (the fake one) indexes the open
/// files: how many readings past the open files are started for the answers
/// that come, and the frames meanwhile. The reading runs on its own thread,
/// as in the app.
///
/// `cargo test --release --test e2e perf::trace_tray_while_indexing -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn trace_tray_while_indexing_fake_lsp() {
    use spatialcoding::trace::{actions, Direction};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    indexing_fixture(&root);
    let mut harness = app();
    harness.app_state_mut().reach.inline = false;
    harness.state_mut().open_folder(root);
    harness.run();
    let start = Instant::now();
    // A quarter of the files open: the rest is what the tray reads.
    let paths: Vec<std::path::PathBuf> =
        spatialcoding::workspace::folder_text_files(harness.app_state())
            .iter()
            .step_by(4)
            .cloned()
            .collect();
    let opened = spatialcoding::workspace::open_files(harness.app_state_mut(), &paths).len();
    actions::open(
        harness.app_state_mut(),
        spatialcoding::model::ConstructKey::new("src/group_0/file_1.rs"),
        Direction::Callers,
    );
    let frame_interval = Duration::from_secs_f64(1.0 / 60.0);
    let mut frames = Vec::new();
    let mut settled = 0;
    while settled < 30 {
        assert!(
            start.elapsed() < Duration::from_secs(90),
            "the tray did not settle"
        );
        let frame = Instant::now();
        harness.step();
        let elapsed = frame.elapsed();
        frames.push(elapsed);
        let state = harness.app_state();
        settled = if state.deps.is_waiting() || actions::is_loading(state) {
            0
        } else {
            settled + 1
        };
        std::thread::sleep(frame_interval.saturating_sub(elapsed));
    }
    let state = harness.app_state();
    println!(
        "{opened} files open, settled in {:.2} s: {} answers taken in, {} readings started",
        start.elapsed().as_secs_f64(),
        state.deps.answers(),
        state.reach.started,
    );
    report_frames("tray open while indexing", frames);
}

/// Where the time of a still frame goes, part by part (`spatialcoding::probe`),
/// with the whole repository open, no language server and synthetic edges:
/// the average of 60 frames at the overview, at the bars and at the text,
/// and the whole frame beside the sum of its parts (the rest is egui's own).
/// Nothing asserts on the numbers.
///
/// `cargo test --release --test e2e perf::frame_parts -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn frame_parts_with_the_whole_repository() {
    const SAMPLES: u32 = 60;
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root);
    harness.run();
    spatialcoding::workspace::open_all_files(harness.app_state_mut());
    harness.step();
    add_synthetic_edges(harness.app_state_mut());
    spatialcoding::workspace::apply_layout_keeping_selection(harness.app_state_mut());
    for _ in 0..80 {
        harness.step();
    }
    let state = harness.app_state();
    println!(
        "{} files, {} folders, {} edges, level {}",
        state.node_store.file_nodes.len(),
        state.node_store.folder_nodes.len(),
        state.edge_store.all_edges().count(),
        state.canvas_mode().name(),
    );
    for (label, zoom) in [
        ("overview (L5)", 0.005),
        ("bars (L3)", 0.06),
        ("text (L1)", 0.6),
    ] {
        {
            let vp = &mut harness.app_state_mut().viewport;
            vp.zoom = zoom;
            vp.target_zoom = zoom;
        }
        // The first frames at a zoom fill caches, and the first of all come
        // while the threads that opened the files are still winding down.
        for _ in 0..40 {
            harness.step();
        }
        spatialcoding::probe::take();
        spatialcoding::probe::enable(true);
        let start = Instant::now();
        for _ in 0..SAMPLES {
            harness.step();
        }
        let whole = start.elapsed().as_secs_f64() * 1000.0 / f64::from(SAMPLES);
        spatialcoding::probe::enable(false);
        let parts = spatialcoding::probe::take();
        let per_frame = |time: Duration| time.as_secs_f64() * 1000.0 / f64::from(SAMPLES);
        // The parts of the canvas are inside "canvas".
        let top: f64 = parts
            .iter()
            .filter(|(name, _, _)| !name.starts_with("canvas: "))
            .map(|(_, time, _)| per_frame(*time))
            .sum();
        println!("{label}: {whole:.2} ms a frame, {top:.2} in the parts below");
        for (name, time, _) in &parts {
            if per_frame(*time) >= 0.01 {
                println!("  {name:<42} {:6.2} ms", per_frame(*time));
            }
        }
        // What egui does with the frame after the app made it.
        let shapes = harness.output().shapes.clone();
        let count = shapes.len();
        let ctx = harness.ctx.clone();
        let best = (0..5)
            .map(|_| {
                let start = Instant::now();
                drop(ctx.tessellate(shapes.clone(), 1.0));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .fold(f64::INFINITY, f64::min);
        let primitives = ctx.tessellate(shapes, 1.0);
        let vertices: usize = primitives
            .iter()
            .map(|primitive| match &primitive.primitive {
                egui::epaint::Primitive::Mesh(mesh) => mesh.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum();
        println!("  tessellate: {count} shapes -> {vertices} vertices in {best:.2} ms (best of 5)");
        // The same without the edges: what is left is not theirs.
        harness.app_state_mut().edge_style.show_edges = false;
        harness.step();
        harness.step();
        let shapes = harness.output().shapes.clone();
        let count = shapes.len();
        let start = Instant::now();
        let times: Vec<f64> = (0..5)
            .map(|_| {
                let start = Instant::now();
                drop(ctx.tessellate(shapes.clone(), 1.0));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        let _ = start;
        println!(
            "  without the edges: {count} shapes, tessellated in {:.2} ms (best of 5)",
            times.iter().copied().fold(f64::INFINITY, f64::min)
        );
        harness.app_state_mut().edge_style.show_edges = true;
        harness.step();
    }
}

/// The File nodes panel with a selection (TASK-140): its import actions ask
/// every frame whether the selection has importers or imports to open. Opens
/// this repository's sources, selects one file and times frames with the
/// panel closed, open, open after the folder's file list was read again
/// (the links are worked out again on a worker thread), and with every file
/// selected.
///
/// `cargo test --release --test e2e perf::file_nodes_panel -- --ignored --nocapture`
#[test]
#[ignore = "timing measurement; run with --release --ignored --nocapture"]
fn file_nodes_panel_with_a_selection() {
    use spatialcoding::state::RightPanel;
    let root = std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut harness = app();
    let no_server: Launcher =
        std::sync::Arc::new(|_, _| Err("perf test: no language server".into()));
    harness.app_state_mut().lsp.manager.set_launcher(no_server);
    harness.state_mut().open_folder(root.clone());
    harness.run();
    let mut sources: Vec<std::path::PathBuf> =
        spatialcoding::workspace::folder_text_files(harness.app_state())
            .iter()
            .filter(|p| p.starts_with(root.join("src")))
            .cloned()
            .collect();
    sources.sort();
    let ids = spatialcoding::workspace::open_files(harness.app_state_mut(), &sources);
    let selected = ids[sources
        .iter()
        .position(|p| p.ends_with("src/workspace.rs"))
        .unwrap()];
    harness.app_state_mut().left_panel = None;
    for _ in 0..40 {
        harness.step();
    }
    println!(
        "{} files open",
        harness.app_state().node_store.file_nodes.len()
    );
    let frames = |harness: &mut crate::common::App| {
        let start = Instant::now();
        for _ in 0..FRAMES {
            harness.step();
        }
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES)
    };
    harness.app_state_mut().selection.select(selected);
    println!(
        "{:>34}: {:7.2} ms/frame",
        "panel closed, one file selected",
        frames(&mut harness)
    );

    harness.app_state_mut().right_panel = Some(RightPanel::FileNodes);
    let start = Instant::now();
    harness.step();
    println!(
        "{:>34}: {:7.2} ms",
        "first frame with the panel",
        start.elapsed().as_secs_f64() * 1000.0
    );
    // The folder's import links are worked out on a worker meanwhile.
    while spatialcoding::folder_imports::poll(harness.app_state()) {
        std::thread::sleep(Duration::from_millis(1));
    }
    println!(
        "{:>34}: {:7.2} ms",
        "folder imports on the worker",
        start.elapsed().as_secs_f64() * 1000.0
    );
    println!(
        "{:>34}: {:7.2} ms/frame",
        "panel open, one file selected",
        frames(&mut harness)
    );

    // A Git refresh or a disk change reads the folder's file list again.
    harness.app_state_mut().folder_files_cache.replace(None);
    println!(
        "{:>34}: {:7.2} ms/frame",
        "file list read again",
        frames(&mut harness)
    );

    let all = harness.app_state().node_store.all_file_ids();
    harness.app_state_mut().selection.select_all(all);
    let start = Instant::now();
    harness.step();
    println!(
        "{:>34}: {:7.2} ms",
        "first frame, every file selected",
        start.elapsed().as_secs_f64() * 1000.0
    );
    println!(
        "{:>34}: {:7.2} ms/frame",
        "panel open, every file selected",
        frames(&mut harness)
    );
    harness.app_state_mut().right_panel = None;
    println!(
        "{:>34}: {:7.2} ms/frame",
        "panel closed, every file selected",
        frames(&mut harness)
    );
}
