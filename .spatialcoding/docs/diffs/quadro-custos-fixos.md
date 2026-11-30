# A still frame does half the work

A frame redid three things whatever happened on screen: it walked the path of every node to find its folder, copied and sorted every path for the undo history, and measured each edge from its start for each of its 64 pieces. This round times the parts of a frame, then keeps or shortens those three: a still frame goes from 13.3 to about 4.5 ms at the overview and from 4.5 to about 2.3 ms at the text.

## Timing the parts of a frame

No profiler runs with the perf cases, so the frame's parts are wrapped in scopes that add up their time while a case measures and read one flag otherwise. The new case prints them at three zoom levels.

- `src/probe.rs::scope()`
- `src/probe.rs::enable()`
- `src/probe.rs::take()`
- `src/probe.rs::Scope`
- `src/app.rs::impl eframe::App for SpatialCodingApp::update()`
- `src/app.rs::impl SpatialCodingApp::draw_canvas()`
- `tests/e2e/perf.rs::frame_parts_with_the_whole_repository()`

## Which folder holds a node is kept

[file_folder](spatialcoding://construct?path=src%2Fnodes%2Fnode_store.rs%3A%3ANodeStore%3A%3Afile_folder) and `folder_parent` read a hierarchy worked out when a node is added or removed, instead of hashing the ancestors of a path on every call. The folder bounds and the hidden sets, which ask it of every node each frame, went from about 2.3 ms to 0.4.

- `src/nodes/node_store.rs::Hierarchy`
- `src/nodes/node_store.rs::impl NodeStore::hierarchy()`
- `src/nodes/node_store.rs::impl NodeStore::file_folder()`
- `src/nodes/node_store.rs::impl NodeStore::folder_parent()`
- `src/nodes/node_store.rs::impl NodeStore::nested_folders()`
- `src/nodes/node_store.rs::impl NodeStore::generation()`
- `src/nodes/node_store.rs::impl NodeStore::update_folder_bounds()`
- `src/app.rs::is_pass_through()`

## The undo history copies the canvas only when it changed

A number read from the nodes says whether the snapshot would be another; the snapshot itself is taken only then. A change that is waiting to settle becomes a step from the snapshot already taken.

- `src/undo.rs::impl Snapshot::mark()`
- `src/undo.rs::impl History::watch()`
- `src/undo.rs::impl History::commit()`
- `src/undo.rs::impl History::observe()`
- `src/undo.rs::undo()`
- `src/undo.rs::redo()`

## An edge is cut into pieces in one walk

The gradient of an edge is 64 pieces of its curve. Each cut now starts where the last one ended; the pieces are within a hundredth of a pixel of the old ones.

- `src/edges/geometry.rs::polyline_pieces()`

## Tests

- `src/probe.rs::mod tests::a_part_is_timed_only_while_measuring_and_its_runs_are_added_up()`
- `src/nodes/node_store.rs::mod tests::the_folder_of_a_node_is_the_one_of_now_after_nodes_are_added_removed_or_cleared()`
- `src/undo.rs::mod tests::a_canvas_watched_by_its_mark_is_copied_only_when_the_mark_changes()`
- `src/edges/geometry.rs::mod tests::the_pieces_of_a_polyline_are_where_measuring_each_from_the_start_puts_them()`
