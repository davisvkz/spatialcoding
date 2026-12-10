# Pin which workspace event drops which derived state

TASK-155 looked as though cache drops were scattered: the Git comparison was
invalidated in five places, the highlights in three, the folder file list in
two. Research for TASK-157 showed each drop belongs to the event that changes
that cache's input, and a single shared "drop everything" call would re-read
the folder on every file close (decision-215). This round therefore changes
no production code. It adds tests that pin both what each event drops and
what it keeps.

## The pinned events

[marked_state](spatialcoding://construct?path=src%2Fworkspace%2Ftests.rs%3A%3Amarked_state)
opens two files and marks every derived state. Each test then runs one event
and compares the result with a
[Kept](spatialcoding://construct?path=src%2Fworkspace%2Ftests.rs%3A%3AKept)
value. Check that each expected value fits the event's input: the folder file
list survives a file close, and a new file in the folder leaves the Git
comparison alone. Nine deliberate breaks were tried, one per pinned behavior,
and each one failed at least one of these tests.

- `src/workspace/tests.rs::Kept`
- `src/workspace/tests.rs::marked_state()`
- `src/workspace/tests.rs::kept()`
- `src/workspace/tests.rs::closing_a_file_drops_the_comparison_its_highlights_and_the_layout_but_not_the_folder_list()`
- `src/workspace/tests.rs::clearing_the_canvas_drops_the_comparison_and_every_highlight_but_not_the_folder_list_or_the_layout()`
- `src/workspace/tests.rs::rebuilding_the_edges_drops_the_comparison_only()`
- `src/workspace/tests.rs::a_file_saved_with_the_same_line_count_drops_the_comparison_its_highlights_and_the_folder_list()`
- `src/workspace/tests.rs::a_file_saved_longer_also_drops_the_layout()`
- `src/workspace/tests.rs::a_new_file_in_the_folder_drops_the_folder_list_only()`

## The events under test

These are the functions whose behavior the tests pin. None of them changed.

- `src/workspace/open.rs::remove_nodes()`
- `src/workspace/open.rs::clear_canvas()`
- `src/workspace/edges.rs::rebuild_edges()`
- `src/workspace/fs_sync.rs::apply_fs_changes()`
