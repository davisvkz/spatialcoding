# Edges no longer blink while a language server indexes

The user saw dependency lines appear and then vanish seconds later. TASK-66 had fixed this (decision-93), but its code was never committed. When rust-analyzer turned Ready, the indexer still cleared the symbols of every file answered while it said Indexing, so a file's edges came one by one and then all left at once. The indexer now keeps what it knows while it asks again, and a failed retry keeps it too (TASK-134, decision-177).

## Asking again without forgetting

[ask_again](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Aask_again) marks a file's references `outdated` and asks again. It flags no change, because the canvas draws the same thing. The new symbols take the references of the symbol at the same place, and the graph is flagged changed only when [visible](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3Avisible), what the canvas draws of the file, differs. A file counts as answered only once nothing is outdated.

- `src/analysis/dependencies/indexer.rs::SymbolEntry`
- `src/analysis/dependencies/indexer.rs::impl FileEntry::answered()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::tick()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::ask_again()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::receive()`
- `src/analysis/dependencies/indexer.rs::visible()`

## A failed retry keeps what was known

A References or Symbols answer that fails for a file being asked again keeps the earlier uses and lets the file settle. A first answer that fails still gives no uses.

- `src/analysis/dependencies/indexer.rs::impl FileEntry::has_outdated()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::receive()`

## Tests

The unit tests cover asking again and failed answers without a server. The e2e test opens this repository with the real rust-analyzer and fails if any language-server edge leaves while nothing is edited: 46 left in the first minute before the fix, none after.

- `src/analysis/dependencies/indexer.rs::tests::asking_again_keeps_the_edges_until_the_new_references_arrive()`
- `src/analysis/dependencies/indexer.rs::tests::a_failed_answer_keeps_the_references_it_was_asked_to_refresh()`
- `tests/e2e/edge_flicker.rs::no_edge_is_dropped_and_drawn_again_while_rust_analyzer_indexes()`
- `tests/e2e/main.rs`
