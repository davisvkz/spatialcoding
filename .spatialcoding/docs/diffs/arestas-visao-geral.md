# The edges pass their filters once a frame

Drawing the edges did the same work several times: every edge went through the filters four times a frame, and most were then dropped for being out of view or too short, after their two ends had been worked out. The filters now run once, the drop comes first, and the shapes reach the painter together. With the measurement made steadier the gain is smaller than the last round's numbers suggested: the edges go from 0.74 to 0.56 ms at the overview, 0.58 to 0.36 at the bars and 0.27 to 0.16 at the text.

## The filters, once for both layers

[candidates](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Acandidates) keeps what is left of the edges after the filters and what they worked out; the web below the nodes and the selection's edges above read the same list.

- `src/edges/renderer.rs::Candidate`
- `src/edges/renderer.rs::candidates()`
- `src/edges/renderer.rs::draw_edges()`
- `src/edges/edge_store.rs::impl EdgeStore::get()`
- `src/app.rs::impl SpatialCodingApp::draw_canvas()`
- `src/app.rs::impl SpatialCodingApp::draw_edges()`

## Dropped before the ends are worked out

Both ends of an edge are on the rects of its two nodes. When those rects together are out of view, or their diagonal is shorter than the shortest edge drawn, the edge is dropped without looking anything else up. The rects are grown by 16 px (`END_SLACK_PX`) to be on the safe side.

- `src/edges/renderer.rs::draw_edges()`

## Less work for an edge that is drawn

The shapes are handed over in one go. A curve drawn as one shape is not sampled, a gradient works out only the pieces it draws, and how many folders apart the two files are is read from hashes kept on the nodes.

- `src/edges/renderer.rs::gap_gradient()`
- `src/edges/geometry.rs::polyline_pieces_where()`
- `src/edges/geometry.rs::polyline_pieces()`
- `src/nodes/file_node.rs::impl FileNode::folders_apart()`
- `src/nodes/file_node.rs::impl FileNode::new()`

## Measuring

The frame case warms up longer, measures more frames, and prints the shapes of a frame and the time to tessellate them, with the edges and without.

- `tests/e2e/perf.rs::frame_parts_with_the_whole_repository()`

## Tests

- `src/edges/geometry.rs::mod tests::two_file_nodes_are_as_many_folders_apart_as_their_paths()`
- `src/edges/geometry.rs::mod tests::the_pieces_kept_of_a_polyline_are_the_same_pieces_it_has_among_all()`
