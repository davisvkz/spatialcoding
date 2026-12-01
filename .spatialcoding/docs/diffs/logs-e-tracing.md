# A log file that says what was slow and what failed

The app logged a few warnings to stderr, which a desktop app rarely shows. Now it logs with `tracing` to stderr and to a JSON-lines file of its own for each run of the program (`app-YYYYMMDD-HHMMSS-PID.jsonl`, the last 30 kept) in `~/.local/state/spatialcoding/logs/`. Every background job is a span whose end records how long it took, failures are warnings with the error as a field, a panic on any thread is logged with a backtrace, and a slow frame says which of its parts was slow. A frame with nothing to report costs about 20 `Instant::now` calls more (decisions 172 to 174, doc-3 "Logs").

## Where the events go

[init](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Ainit) installs the two sinks with their own filters (`RUST_LOG` for stderr, `SPATIALCODING_LOG` for the file) and the panic hook. [create_run_file](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Acreate_run_file) names this run's file after its start and removes the oldest runs. Only `main` calls it, so the tests have no global subscriber; [capture](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Acapture) gives a test the events of one closure.

- `src/telemetry.rs::init()`
- `src/telemetry.rs::log_dir()`
- `src/telemetry.rs::run_file_name()`
- `src/telemetry.rs::prune()`
- `src/telemetry.rs::create_run_file()`
- `src/telemetry.rs::install_panic_hook()`
- `src/telemetry.rs::capture()`
- `src/main.rs::main()`
- `Cargo.toml`

## Slow frames

The probe gained a second mode that keeps the parts of the current frame only, separate from the totals the perf cases read. [FrameWatch](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3AFrameWatch) times each `update` and logs a slow frame with its parts, at most once a second, plus a summary of frame times every minute. `update` is now a wrapper around the old body, `update_frame`.

- `src/probe.rs::scope()`
- `src/probe.rs::frame()`
- `src/telemetry.rs::impl FrameWatch::observe()`
- `src/telemetry.rs::impl FrameWatch::record()`
- `src/app.rs::impl SpatialCodingApp::update()`
- `src/app.rs::impl SpatialCodingApp::update_frame()`

## Background jobs as spans

Each job opens a span where it starts, either with `#[tracing::instrument]` or with a span entered in its worker thread, and records its counts when it ends. Code that runs every frame gets no span. Language servers log their start time, timeouts, a closed server and requests that failed or took 2 s or more.

- `src/app.rs::impl SpatialCodingApp::open_folder()`
- `src/workspace.rs::open_files()`
- `src/workspace.rs::rebuild_edges()`
- `src/workspace.rs::apply_dependency_edges()`
- `src/workspace.rs::refresh_relations()`
- `src/fs/loader.rs::load_directory_filtered()`
- `src/layout/hierarchical.rs::apply_layout()`
- `src/model/cache.rs::impl ConstructCache::fill()`
- `src/trace/reach.rs::read()`
- `src/analysis/lsp/manager.rs::start_worker()`
- `src/analysis/lsp/client.rs::impl LspClient::start_with()`
- `src/analysis/lsp/client.rs::impl LspClient::request_timeout()`
- `src/analysis/lsp/environment.rs::load()`
- `src/analysis/lsp/install.rs::impl Installer::install()`
- `src/git/changes.rs::impl WorkingTreeChanges::request()`
- `src/git/comparison.rs::impl GraphComparison::request()`
- `src/ui/changes_panel.rs::impl Fetch::spawn()`
- `src/ui/search_panel.rs`
- `src/server/bridge.rs::serve()`
- `src/server/github.rs::fetch_tree()`
- `src/fs/watcher.rs::impl FileWatcher::new()`

## Failures that were dropped

A worker that stops without answering is an error ([worker_lost](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Aworker_lost)), and a failed job is a warning ([job_failed](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Ajob_failed)). A command that failed, a trace action that did not apply and a reply the language server could not get are logged now, where before they were thrown away with `let _ =`. The old `log::` calls became events with fields.

- `src/telemetry.rs::job_failed()`
- `src/telemetry.rs::worker_lost()`
- `src/ui/trace_tray/mod.rs::apply()`
- `src/app.rs::impl SpatialCodingApp::execute_command()`
- `src/layout/pins.rs`
- `src/settings_store.rs::load()`
