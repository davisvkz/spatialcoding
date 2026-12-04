# Module and Code lay a file's cards out in call columns

At Module and Code a file now looks like the Etchpad's `diff-overlay` and
`feature-flow` replays:

- the `use` lines, the `mod` items and the cards with no relation are in a
  column at the top left;
- the cards that call one another sit in columns inside a framed lane, from
  caller to callee (no wires are drawn between cards of one file);
- the file is as large as all of that.

A file box `node_width` wide could not hold columns. So the levels now have
two shapes, and a file is laid out again when the level changes shape
(TASK-142, decision-199).

## The uses inside a file

[top_level_uses](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Atop_level_uses)
reads the identifier leaves of each top-level card and resolves them against
the names of the other top-level cards of the file:

- a declaration wins over an impl of the same name, so `impl X` uses `struct X`;
- a name inside a card counts only when a single top-level card holds it;
- comments and strings are skipped.

No language server is asked.

- `src/canvas/semantic.rs::top_level_uses()`
- `src/canvas/semantic.rs::impl CachedFile`

## The layout in columns

[flow](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACardLayout%3A%3Aflow)
replaces the rows that wrapped:

- The loose column holds the file's wells and the cards no use touches.
- Each connected component of the uses is a lane
  ([lanes_of](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Alanes_of)).
- Inside a lane, cards go in columns by longest path, ordered by barycenter
  ([columns_of](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Acolumns_of)).
- The children of a container are stacked.
- x is laid out in pixels and kept as fractions of the file width, so the
  projection of a card is unchanged.
- Module uses the same layout.

- `src/canvas/semantic.rs::impl CardLayout::flow()`
- `src/canvas/semantic.rs::lanes_of()`
- `src/canvas/semantic.rs::columns_of()`
- `src/canvas/semantic.rs::natural_widths()`
- `src/canvas/semantic.rs::impl Packing`
- `src/canvas/semantic.rs::impl SemanticCache::flow_size()`

## Two shapes of a file node

[Shape](spatialcoding://construct?path=src%2Fnodes%2Ffile_node.rs%3A%3AShape)
says whether a file is drawn as its source or as its cards. The levels pick a
shape:

- Classic, Architecture and Package draw the source;
- Module and Code draw the cards.

[size](spatialcoding://construct?path=src%2Fnodes%2Ffile_node.rs%3A%3AFileNode%3A%3Asize)
follows the shape. `extra_rows` and the `slot_*` sizes are gone, so a Classic
file is as tall as its source again.

- `src/nodes/file_node.rs::Shape`
- `src/nodes/file_node.rs::impl FileNode::size()`
- `src/nodes/file_node.rs::impl FileNode::cards()`
- `src/canvas/semantic.rs::impl CanvasMode::shape()`
- `src/nodes/node_store.rs::impl NodeStore::update_folder_bounds()`
- `src/layout/hierarchical.rs::lay_out()`
- `src/layout/hierarchical.rs::layout_group()`

## Changing the level

[set_detail_level](spatialcoding://construct?path=src%2Fworkspace.rs%3A%3Aset_detail_level)
records a
[Reframe](spatialcoding://construct?path=src%2Fstate.rs%3A%3AReframe), and
the app shell resolves it once the card sizes are synced
([follow_level_shape](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Afollow_level_shape)):

- **Same shape:** the camera zooms, as before.
- **Other shape:**
  1. It takes the construct in focus.
  2. It switches to that shape's pins.
  3. It lays the files out again.
  4. It pans so that the construct stays where it was on screen.

- `src/workspace.rs::set_detail_level()`
- `src/workspace.rs::apply_pins_of_shape()`
- `src/state.rs::Reframe`
- `src/app.rs::impl SpatialCodingApp::sync_card_rows()`
- `src/app.rs::impl SpatialCodingApp::follow_level_shape()`
- `src/app.rs::impl SpatialCodingApp::level_anchor()`
- `src/app.rs::impl SpatialCodingApp::anchor_point()`
- `src/app.rs::impl SpatialCodingApp::card_on_screen()`

## Pins per shape

The pins file is version 3. It has a `cards` map beside `files`, and a
version 2 file loads as source pins. Reset manual positions clears both
maps.

- `src/layout/pins.rs::impl PinStore`
- `src/layout/pins.rs::impl PinStore::set_shape()`

## Drawing

- The lanes are framed under the cards.
- The uses only place the cards: no wire is drawn between cards of one file,
  which the user asked to keep as before.
- The Package ghosts are the Module map, scaled into the file card with its
  aspect kept.

- `src/canvas/semantic.rs::paint_lane()`
- `src/canvas/semantic.rs::impl SemanticCache::module_shapes()`
- `src/app.rs::impl SpatialCodingApp::draw_construct_ghosts()`

## Tests

A test that places files or the camera at Module or Code now sets the level
and runs a frame first. Otherwise the relayout of the change of shape undoes
the placement.

Two snapshots show a `main → run → {types, special} → print_stats` file:
`etchpad_module_columns` and `etchpad_code_columns`.

- `src/canvas/semantic.rs::tests::cards_that_use_one_another_go_in_columns_and_the_others_in_the_loose_column()`
- `src/canvas/semantic.rs::tests::uses_are_names_of_the_code_and_an_impl_uses_its_type()`
- `src/canvas/semantic.rs::tests::a_cycle_still_places_every_card_and_the_layout_is_the_same_every_time()`
- `src/layout/pins.rs::tests::each_shape_has_its_own_pins_and_a_version_2_file_has_only_the_source_ones()`
- `tests/e2e/layout_panel.rs::panning_zooming_and_changing_level_inside_a_shape_never_move_a_node()`
- `tests/e2e/snapshots.rs::showing()`
- `tests/e2e/canvas.rs::anatomy_app()`
