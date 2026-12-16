# File nodes panel: the import actions no longer read the folder every frame

With a file selected, the File nodes panel cost about a second a frame: to
decide whether its two import actions had anything to open, it read every
file of the folder from disk and ran the local import analysis over them,
twice a frame, and parsed the selection again for its top-level symbols. The
folder's import links are now kept and worked out again on a worker thread,
and the symbol answers are kept per selection (TASK-140, decision-197).

## The folder's import links, kept

[FolderImports](spatialcoding://construct?path=src%2Ffolder_imports.rs%3A%3AFolderImports)
keeps the `(importer, imported)` pairs for the file list
`folder_text_files` hands out. A new list (file watcher, Git refresh, ignore
list) starts a worker, and the previous links of the same folder serve until
it answers. For a folder never worked out,
[links_for](spatialcoding://construct?path=src%2Ffolder_imports.rs%3A%3AFolderImports%3A%3Alinks_for&excerpt=if%20!wait)
returns `None` to frames and waits for actions.

- `src/folder_imports.rs::FolderImports`
- `src/folder_imports.rs::impl FolderImports::links_for()`
- `src/folder_imports.rs::impl FolderImports::poll()`
- `src/folder_imports.rs::import_links()`
- `src/folder_imports.rs::import_links_if_ready()`
- `src/folder_imports.rs::work_out()`
- `src/state.rs::AppState`

## Who waits and who does not

`import_neighbours` filters the kept links and waits for a folder's first
ones: actions, the palette's availability and MCP keep their answers. The
panel uses the `_if_ready` twins and shows "Looking for the folder's
imports…" while they say `None`.

- `src/workspace.rs::import_neighbours()`
- `src/workspace.rs::import_neighbours_if_ready()`
- `src/workspace.rs::neighbours_with()`
- `src/importers.rs::can_open_importers()`
- `src/importers.rs::can_open_importers_if_ready()`
- `src/importers.rs::can_open_imports_if_ready()`
- `src/ui/files_panel.rs::draw_actions()`

## Top-level symbols of the selection

The count (only while the tooltip shows) and whether a selected file has a
language server to ask are kept until the selection, its texts or Skip
imports change; the server check stops at the first file that answers it.
Details sums the line counts kept on the nodes.

- `src/workspace.rs::SelectionSymbolsMemo`
- `src/workspace.rs::with_selection_memo()`
- `src/workspace.rs::top_level_symbol_count()`
- `src/workspace.rs::selection_server_can_look()`
- `src/ui/files_panel.rs::draw_files_panel()`
- `src/ui/files_panel.rs::draw_details()`

## Tests and measurement

`settle_folder_imports` waits for the worker in e2e tests that read the
import buttons. `perf::file_nodes_panel` (ignored, release) times the panel:
about 2 ms a frame with a selection, where it was about 1000 ms.

- `tests/e2e/common.rs::impl AppExt for App::settle_folder_imports()`
- `tests/e2e/perf.rs::file_nodes_panel_with_a_selection()`
- `tests/e2e/files_panel.rs::import_actions_follow_the_selection_both_ways()`
