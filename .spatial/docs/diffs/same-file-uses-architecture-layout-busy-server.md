# Same-file uses, Architecture cards, layout fit and busy language servers

This round commits four tasks found while testing on fd and ripgrep. The
trace tray missed callers in the same file. Architecture showed one card for
projects with a single top folder. The layout grew too wide and tall, with
many wires going backwards. A busy language server held its edges without
saying why. Read the sections in order: each one is a separate commit.

## Same-file uses become relations between constructs (TASK-146)

[usage_occurrences_up_to](spatialcoding://construct?path=src%2Fanalysis%2Fdependencies%2Fmod.rs%3A%3Ausage_occurrences_up_to)
now keeps references in the symbol's own file when asked (`Uses::WithOwnFile`),
skipping its definition and capping them apart from the cross-file uses.
[EdgeStore](spatialcoding://construct?path=src%2Fedges%2Fedge_store.rs%3A%3AEdgeStore)
stores those edges in a separate map, so `all_edges()` and every file-level
consumer stay free of self-edges. Check that only `relation_edges()` readers
see them, and that the renderer draws them only at Module and Code.

- `src/analysis/dependencies/mod.rs::Uses`
- `src/analysis/dependencies/mod.rs::usage_occurrences()`
- `src/analysis/dependencies/mod.rs::usage_occurrences_up_to()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::symbol_links()`
- `src/analysis/dependencies/indexer.rs::links_beyond()`
- `src/edges/edge_store.rs::impl EdgeStore::inner_edges()`
- `src/edges/edge_store.rs::impl EdgeStore::relation_edges()`
- `src/edges/edge_store.rs::impl EdgeStore::add_full()`
- `src/edges/renderer.rs::candidates()`
- `src/edges/renderer.rs::draw_edges()`
- `src/workspace.rs::refresh_relations()`
- `src/workspace.rs::refresh_relations_in_background()`
- `src/trace/reach.rs::read()`
- `src/server/api.rs::query()`
- `tests/e2e/trace_tray.rs::a_caller_in_the_same_file_is_listed_and_the_file_graph_has_no_self_edge()`
- `tests/e2e/canvas.rs::a_use_inside_one_file_is_a_wire_between_its_cards_only_where_cards_are_drawn()`

## Architecture cards under a single top folder (TASK-147)

[architecture_cards](spatialcoding://construct?path=src%2Ffolder_actions.rs%3A%3Aarchitecture_cards)
steps into the only folder while no file sits beside it. The first level
that holds more than one thing becomes the cards.
[band_clear_of](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Aband_clear_of)
moves a directory title below the titles already placed, so nested titles no
longer cover each other.

- `src/folder_actions.rs::architecture_cards()`
- `src/canvas/card_style.rs::band_clear_of()`
- `src/app.rs::impl SpatialCodingApp::semantic_folder_visibility()`
- `src/app.rs::impl SpatialCodingApp::draw_folder_nodes()`
- `src/app.rs::impl SpatialCodingApp::draw_folder_card()`
- `tests/e2e/canvas.rs::architecture_under_one_top_folder_draws_its_directories_as_cards_with_wires()`
- `tests/e2e/canvas.rs::architecture_shows_nested_directories_and_uniform_file_ghosts()`

## Layout fits the screen with fewer backward wires (TASK-148)

A card's width now counts each line up to 120 characters. Rank breaking also
cuts a group more than twice as tall as it is wide.
[break_cycles](spatialcoding://construct?path=src%2Flayout%2Fhierarchical.rs%3A%3Abreak_cycles)
replaces DFS back edges with a weighted Eades-Lin-Smyth order, which breaks
each cycle at its lightest uses.

- `src/canvas/semantic.rs::impl CardLayout::flow()`
- `src/layout/hierarchical.rs::break_ranks()`
- `src/layout/hierarchical.rs::rank_items()`
- `src/layout/hierarchical.rs::break_cycles()`
- `src/layout/hierarchical.rs::lay_out()`

## A busy language server says what it is doing (TASK-149)

[Progress](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fclient.rs%3A%3AProgress)
keeps the title and message of each work-done progress. The manager passes
them to the Edges tab line, the canvas activity line and MCP `lsp_servers`.
The release rule is unchanged: a held server is released only once Ready.

- `src/analysis/lsp/client.rs::Progress`
- `src/analysis/lsp/client.rs::dispatch()`
- `src/analysis/lsp/manager.rs::impl LspManager::activity()`
- `src/analysis/lsp/manager.rs::loading_text()`
- `src/analysis/dependencies/indexer.rs::ServerProgress`
- `src/ui/edges_panel.rs::progress_line()`
- `src/server/api.rs::lsp_servers()`
- `tests/e2e/fake_lsp.rs::Busy`
- `tests/e2e/edges_panel.rs::a_busy_server_says_what_it_does_holds_its_edges_and_asks_again_when_done()`
