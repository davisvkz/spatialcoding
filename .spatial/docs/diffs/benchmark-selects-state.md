# The File nodes panel benchmark selects src/state.rs

The File nodes panel benchmark selected `src/workspace.rs` because that file
had many import links. The split in TASK-155 turned that path into a 33-line
root, so the benchmark kept running but timed a light selection. This round
points it at `src/state.rs`, the source file with the most import links today
(TASK-156).

## The selected file

The only change is which file the benchmark selects. Every frame, the panel
filters the folder's import links by the selection, so the selected file
needs many imports and many importers. `src/state.rs` has 56 `crate::`
references and 64 importing modules; the old `src/workspace.rs` had 78 and 28.
The new numbers are recorded in doc-2 under "File nodes panel with a selection".

- `tests/e2e/perf.rs::file_nodes_panel_with_a_selection()`
