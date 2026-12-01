# Applying the dependency edges no longer stalls the UI on each answer

Each rust-analyzer answer took 375 to 478 ms on the UI thread on this repository. The time went to working out every link again: every file that uses a symbol was parsed again, and positions were found by reading files from the start. Then the request queue was rebuilt after each answer. Now the links are kept per symbol and read from trees the indexer already has, and the queue stops early. No slow frame over 50 ms is led by `poll_lsp` any more (TASK-133, decision-179).

## Statements from trees already parsed

[with_known](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Fstatements.rs%3A%3AStatementFinder%3A%3Awith_known) takes the local analysis's trees for the files whose text they were parsed from. [offset](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Fstatements.rs%3A%3AStatementFinder%3A%3Aoffset) finds a position through a line index instead of reading from the start.

- `src/analysis/dependencies/statements.rs::StatementFinder`
- `src/analysis/dependencies/statements.rs::impl StatementFinder::with_known()`
- `src/analysis/dependencies/statements.rs::impl StatementFinder::offset()`
- `src/analysis/dependencies/statements.rs::impl StatementFinder::name_span()`
- `src/analysis/dependencies/statements.rs::impl StatementFinder::at()`
- `src/analysis/dependencies/statements.rs::impl StatementFinder::relationship_at()`
- `src/analysis/dependencies/local.rs::impl ParseCache::known_trees()`

## Links kept per symbol

[links](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Alinks) works out only the symbols whose revision is new, through [symbol_links](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Asymbol_links). A retry that changes nothing keeps the revision. Held servers are worked out ahead of time, 4 ms per call at most.

- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::links()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::symbol_links()`
- `src/analysis/dependencies/indexer.rs::TargetLinks`
- `src/analysis/dependencies/indexer.rs::next_revision()`
- `src/analysis/dependencies/indexer.rs::open_fingerprint()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::receive()`

## A queue that knows what each server has waiting

[pump](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Apump) stops once no server with jobs waiting has room, and `release_finished` reads the count instead of walking the queue.

- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::pump()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::enqueue()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::release_finished()`

## Measuring it

`poll_lsp` and `apply_dependency_edges` are split into probe parts, and the indexing perf cases print them.

- `src/workspace.rs::poll_lsp()`
- `src/workspace.rs::apply_dependency_edges()`
- `tests/e2e/perf.rs::measure_indexing()`
