# A Classic file name has one size and stands in the node's top strip

At Classic the file name floated above its node, followed the zoom and was
shrunk to the node's width, so it vanished in the overview. The reference
draws it at 12 px at every zoom, with its letters ending 20 world px under
the node's top, and keeps it readable when it is wider than the node
(TASK-138.4, decision-191).

## The name

[file_label_anchor](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afile_label_anchor)
puts the bottom of the name's line at the bottom of the strip a node keeps
free above its code, plus the room under the letters. The strip scales with
the zoom and the name does not: inside the node at zoom 1 and 0.6, across
and above the border in the overview.
[file_label](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afile_label)
paints it without fitting it to the node.

- `src/canvas/classic.rs::file_label_anchor()`
- `src/canvas/classic.rs::file_label()`
- `src/canvas/classic.rs::FILE_NAME_PX`

## The sticky pill

[sticky_pill](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Asticky_pill)
is a small near-black box with a dark border, where the levels keep their
capsule.

- `src/canvas/classic.rs::sticky_pill()`

## Painted after the nodes

The name is now inside its node when zoomed in, where the node's fill would
cover it, so
[draw_file_nodes](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_file_nodes&excerpt=classic_names.push)
collects the Classic names and pills and paints them after every node. The
levels are unchanged.

- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`

## Tests

- `tests/e2e/canvas.rs::the_classic_file_name_sits_in_the_top_strip_zoomed_in_and_above_the_border_zoomed_out()`
- `tests/e2e/canvas.rs::the_classic_file_name_is_not_shrunk_to_the_node()`
- `tests/e2e/canvas.rs::the_classic_sticky_pill_is_a_small_dark_box()`
