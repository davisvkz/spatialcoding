# Relations are worked out off the UI thread, and a card's file is parsed once

The frame watchdog caught frames hanging for seconds while a folder opened and indexed. In a release build of this repository, the first rebuild of the relations took 587 ms on the UI thread, almost all of it reading the constructs of every file. The cards of the semantic levels took 975 ms at startup, because each file was parsed twice, one file after another. Now the frame hands the relations to a worker, and the cards parse each file once, several files at a time (TASK-132, decision-176).

## Relations on a worker

[refresh_relations_in_background](spatialcoding://construct?path=src%2Fworkspace.rs%3A%3Arefresh_relations_in_background) runs every frame. When the edges or the texts changed, it copies what the worker needs and starts it. It installs the answer on the frame that receives it, and keeps the old relations until then. [ConstructCache::current](spatialcoding://construct?path=src%2Fmodel%2Fcache.rs%3A%3AConstructCache%3A%3Acurrent) tells which constructs need no new read. The synchronous `refresh_relations` stays for the structure panel and the tests.

- `src/workspace.rs::refresh_relations_in_background()`
- `src/workspace.rs::relations_stamp()`
- `src/workspace.rs::refresh_relations()`
- `src/model/cache.rs::impl ConstructCache::current()`
- `src/model/cache.rs::impl ConstructCache::insert()`
- `src/state.rs::AppState`
- `src/app.rs::impl SpatialCodingApp::update_frame()`

## Cards: one parse per file, many files at once

[CachedFile::new](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACachedFile%3A%3Anew) parses each file once. It walks the same tree for its blocks and for its constructs. [prepare_all](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ASemanticCache%3A%3Aprepare_all) builds the cards of new files in parallel.

- `src/canvas/semantic.rs::impl CachedFile::new()`
- `src/canvas/semantic.rs::impl SemanticCache::prepare_all()`
- `src/canvas/semantic.rs::impl FileBlocks::from_tree()`
- `src/analysis/scopes.rs::extract_parsed()`
- `src/app.rs::impl SpatialCodingApp::sync_card_rows()`

## Measuring it

The probe part `relations, reach, trace view` is split into three parts. The indexing perf case runs at the Module level and prints each part's total and worst frame. The trace tray test now waits for the worker with `settle_relations`.

- `tests/e2e/perf.rs::measure_indexing()`
- `tests/e2e/common.rs`
- `tests/e2e/trace_tray.rs::a_still_frame_works_nothing_out_and_each_change_is_seen_once_worked_out()`
