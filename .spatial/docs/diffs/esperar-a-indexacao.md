# A language server's edges show once it has finished indexing

While rust-analyzer loads a workspace, its answers come a few at a time and may be incomplete, so the call edges trickled in. A new setting, Wait for indexing, is on by default. It keeps each server's edges off the canvas until that server has finished indexing: Ready for 3 s without a break, or every open file of it answered. Then they come in together. Syntax edges (imports) are never held (TASK-135, decision-178).

## The hold in the indexer

[set_hold_until_ready](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Aset_hold_until_ready) is synced from the setting every frame. [release_finished](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3ADependencyIndexer%3A%3Arelease_finished) runs in `tick` and releases each server once [release_due](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Findexer.rs%3A%3Arelease_due) says so. A released server is not held again. `links()` leaves out the servers not yet released.

- `src/analysis/dependencies/indexer.rs::DependencyIndexer`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::set_hold_until_ready()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::release_finished()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::tick()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::links()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::progress()`
- `src/analysis/dependencies/indexer.rs::release_due()`
- `src/analysis/dependencies/indexer.rs::finished_pass()`
- `src/workspace.rs::poll_lsp()`

## The setting and the Edges tab

The switch sits in the Analysis section. A held server's progress line says its edges come when it is done.

- `src/state.rs::LspSettings`
- `src/ui/edges_panel.rs::progress_line()`
- `src/ui/edges_panel.rs`

## Tests

- `src/analysis/dependencies/indexer.rs::tests::a_server_is_released_once_it_stays_ready_or_has_answered_everything()`
- `src/analysis/dependencies/indexer.rs::tests::language_server_edges_wait_until_their_server_is_released()`
- `tests/e2e/edges_panel.rs::language_server_edges_wait_until_the_server_has_answered_every_open_file()`
- `tests/e2e/edge_flicker.rs::no_edge_is_dropped_and_drawn_again_while_rust_analyzer_indexes()`
