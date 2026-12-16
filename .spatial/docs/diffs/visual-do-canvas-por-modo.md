# The canvas has a look per mode, and Classic is Code Canvas again

Classic reproduces Code Canvas v2 and the semantic levels the Etchpad, but one
theme painted both, in the Etchpad's colors. The canvas now takes its colors and
strokes from a look chosen by the canvas mode; the chrome keeps the theme
(TASK-138.1, decision-181).

## The look

[CanvasLook](spatialcoding://construct?path=src%2Fcanvas%2Flook.rs%3A%3ACanvasLook)
holds the background, the node fill, border, strokes and rounding, and the line
number color. There are two: the levels build theirs from the theme with the
numbers the painters had, and
[classic](spatialcoding://construct?path=src%2Fcanvas%2Flook.rs%3A%3ACanvasLook%3A%3Aclassic)
holds the values measured on the reference captures. A length that grows with
the zoom inside a range of pixels is a `Scaled`.

- `src/canvas/look.rs::CanvasLook`
- `src/canvas/look.rs::Scaled`
- `src/canvas/look.rs::impl CanvasLook::for_mode()`
- `src/canvas/look.rs::impl CanvasLook::levels()`
- `src/canvas/look.rs::impl CanvasLook::classic()`
- `src/state.rs::impl AppState::look()`

## The painters that read it

The background, the file nodes, the ports and the selected folder border read
the look where they read the theme. At Classic a node is a square box of the
canvas color with a 1 px grey border, 2 px and pale blue when selected.

- `src/canvas/renderer.rs::impl CanvasRenderer::draw_background()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/app.rs::impl SpatialCodingApp::draw_ports()`
- `src/app.rs::impl SpatialCodingApp::draw_folder_nodes()`
- `src/app.rs::impl SpatialCodingApp::draw_folder_card()`
- `src/app.rs::impl SpatialCodingApp::draw_semantic_file_card()`

## Tests and pictures

One e2e test reads the painted box at Classic, selected, and at Code. Classic
has two image baselines of its own, with a TypeScript project; the panel
baselines changed only inside the canvas area, which is behind them.

- `tests/e2e/canvas.rs::node_box()`
- `tests/e2e/canvas.rs::classic_nodes_are_square_one_pixel_boxes_on_the_reference_background()`
- `tests/e2e/snapshots.rs::classic_project()`
- `tests/e2e/snapshots.rs::classic_at()`
- `tests/e2e/snapshots.rs::classic_text()`
- `tests/e2e/snapshots.rs::classic_overview()`
