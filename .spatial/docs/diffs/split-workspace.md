# Split src/workspace.rs into modules by concern

`src/workspace.rs` was the most-changed source file: 1,815 lines with 72 free
functions over `AppState`, covering about fifteen unrelated concerns, and its
tests sat in the middle of the file. This round splits it into one module per
concern. Behavior is unchanged (TASK-155, decision-214). Every `workspace::*`
path still resolves, so no caller was edited. Most of the diff is code moved as
it was. Review the sections in order: the first one only moves code, and each
later one pins a duplicate with a test and then merges it.

## The module root and the moves

[src/workspace.rs](spatialcoding://construct?path=src%2Fworkspace.rs) now only
declares the modules and re-exports them with `pub use`. Items moved whole,
including their doc comments and attributes, and their bodies are unchanged.
A script checked that each of the original 1,665 non-blank lines appears
exactly once afterwards. The only edits are these:

- A helper that another module calls became `pub(super)`: `find_file_node`,
  `apply_dependency_edges`, `collect_files`, `collapse_if_long`,
  `comparison_input` and `GRID_STEP`.
- The two `SelectionSymbolsMemo` fields that a test sets became `pub(super)`.
- Two intra-doc links now name their full path.
- The doc comments of
  [clear_canvas](spatialcoding://construct?path=src%2Fworkspace%2Fopen.rs%3A%3Aclear_canvas)
  and
  [open_diff_of_selection](spatialcoding://construct?path=src%2Fworkspace%2Fchanges.rs%3A%3Aopen_diff_of_selection)
  used to sit above the next function. They are back on their own function.

- `src/workspace.rs`
- `src/workspace/open.rs::open_file()`
- `src/workspace/open.rs::clear_canvas()`
- `src/workspace/open.rs::remove_nodes()`
- `src/workspace/open.rs::find_file_node()`
- `src/workspace/editor.rs::editor_command()`
- `src/workspace/notes.rs::follow_link()`
- `src/workspace/layout.rs::apply_layout_keeping_selection()`
- `src/workspace/relations.rs::refresh_relations_in_background()`
- `src/workspace/edges.rs::poll_lsp()`
- `src/workspace/edges.rs::apply_dependency_edges()`
- `src/workspace/changes.rs::open_diff_of_selection()`
- `src/workspace/changes.rs::comparison_input()`
- `src/workspace/fs_sync.rs::apply_fs_changes()`
- `src/workspace/imports.rs::ImportDirection`
- `src/workspace/symbols.rs::SelectionSymbolsMemo`
- `src/workspace/long_files.rs::collapse_if_long()`

## Unfolding the folders around a file, once

`focus_dependency_endpoint` and `pan_to_line` each had their own copy of the
loop that expands the collapsed folders around a file. No test covered either
copy, so two characterization tests came first. They check that the folders
around the file open and that a collapsed folder elsewhere stays collapsed.
Both were seen failing with the loop disabled. The loop then became
[unfold_folders_around](spatialcoding://construct?path=src%2Fworkspace%2Fnavigation.rs%3A%3Aunfold_folders_around).

- `src/workspace/navigation.rs::unfold_folders_around()`
- `src/workspace/navigation.rs::focus_dependency_endpoint()`
- `src/workspace/navigation.rs::pan_to_line()`
- `src/workspace/tests.rs::pan_to_line_opens_the_collapsed_folders_around_the_file_only()`
- `src/workspace/tests.rs::focus_dependency_endpoint_opens_the_collapsed_folders_around_the_file_only()`

## Listing the folder's files, once

`folder_text_files` and `folder_text_files_unfiltered` read the folder tree
with the same code and differed only in the ignore list. A test first pinned
three things: an ignored folder is left out of the first list, that list is
cached, and the folder is kept in the second list. The test was seen failing
with the ignore list dropped. Both functions now call
[folder_files](spatialcoding://construct?path=src%2Fworkspace%2Ffolder_files.rs%3A%3Afolder_files),
and only the first one caches.

- `src/workspace/folder_files.rs::folder_files()`
- `src/workspace/folder_files.rs::folder_text_files()`
- `src/workspace/folder_files.rs::folder_text_files_unfiltered()`
- `src/workspace/tests.rs::the_folder_file_list_skips_ignored_folders_and_is_cached_and_the_unfiltered_list_is_not()`
