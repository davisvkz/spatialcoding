# Split src/app.rs into modules by concern

`src/app.rs` had grown to 3,153 lines. It held the app's lifecycle, the frame
loop, canvas input, folder and file-node painting, and about 30 helpers that
paint code without reading the app. This round splits it by concern, with no
change in behavior or pixels (TASK-150, decision-211). Most of the diff is code
moved as it was. Review the sections in order: the first one only moves code,
and the later ones restructure the two long functions and the few places
whose logic was touched.

## Code painting moved out of the app

The helpers that paint and measure code without the app's state now live in
`canvas::code_text`. The code inside them is unchanged; only the items other
modules call became `pub(crate)`. Their unit tests moved with them. The pin
overlay now imports
[clamp_or_mid](spatialcoding://construct?path=src%2Fcanvas%2Fcode_text.rs%3A%3Aclamp_or_mid)
from there.

- `src/canvas/code_text.rs::draw_code_text()`
- `src/canvas/code_text.rs::draw_code_bars()`
- `src/canvas/code_text.rs::name_x_range()`
- `src/canvas/code_text.rs::paint_cst_tint()`
- `src/canvas/code_text.rs::paint_long_file_marker()`
- `src/canvas/code_text.rs::clamp_or_mid()`
- `src/ui/pin_overlay.rs::paint_node()`

## The module root and its children

[src/app.rs](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp)
keeps the struct, its public API, the persisted settings and the frame loop.
Each child module adds an `impl SpatialCodingApp` block for one concern. A
method another module calls is `pub(super)`; every other method is private.
`project` also gained three small dedups:
[forget_project](spatialcoding://construct?path=src%2Fapp%2Fproject.rs%3A%3ASpatialCodingApp%3A%3Aforget_project),
`tree_ignore` and `reload_tree`. Check that `open_folder` and the
`CloseFolder` action still reset the same state, and that `follow_disk` still
returns before reading the ignore set when nothing is watched.

- `src/app.rs::SpatialCodingApp`
- `src/app.rs::impl SpatialCodingApp::update_frame()`
- `src/app/project.rs::impl SpatialCodingApp::open_folder()`
- `src/app/project.rs::impl SpatialCodingApp::forget_project()`
- `src/app/project.rs::impl SpatialCodingApp::reload_tree()`
- `src/app/project.rs::impl SpatialCodingApp::follow_disk()`
- `src/app/project.rs::impl SpatialCodingApp::run_app_actions()`
- `src/app/level.rs::impl SpatialCodingApp::follow_level_shape()`
- `src/app/level.rs::semantic_area()`
- `src/app/level.rs::code_rows()`
- `src/app/folders.rs::impl SpatialCodingApp::draw_folder_nodes()`
- `src/app/ports.rs::impl SpatialCodingApp::draw_ports()`
- `src/app/welcome.rs::impl SpatialCodingApp::draw_welcome_screen()`

## The canvas of a frame as ordered steps

[draw_canvas](spatialcoding://construct?path=src%2Fapp%2Fcanvas.rs%3A%3ASpatialCodingApp%3A%3Adraw_canvas)
now calls one function per step, in the old order: what was dropped, the
pending camera, the camera's input, preparing the frame, the layers, then
double click, click and drag. The `probe` scope labels are unchanged.
`handle_double_click` returns whether it drilled, which used to be the
`drilled` flag.

- `src/app/canvas.rs::impl SpatialCodingApp::draw_canvas()`
- `src/app/canvas.rs::impl SpatialCodingApp::apply_pending_camera()`
- `src/app/canvas.rs::impl SpatialCodingApp::prepare_frame()`
- `src/app/canvas.rs::impl SpatialCodingApp::paint_layers()`
- `src/app/canvas.rs::impl SpatialCodingApp::handle_double_click()`
- `src/app/canvas.rs::impl SpatialCodingApp::handle_click()`
- `src/app/canvas.rs::impl SpatialCodingApp::handle_drag()`

## File nodes through a per-frame FileFrame

[draw_file_nodes](spatialcoding://construct?path=src%2Fapp%2Ffiles.rs%3A%3ASpatialCodingApp%3A%3Adraw_file_nodes)
builds one
[FileFrame](spatialcoding://construct?path=src%2Fapp%2Ffiles.rs%3A%3AFileFrame)
per frame. It holds what used to be computed before the loop: search hits,
edge spans, related lines and the trace. Each node goes through
[paint_node](spatialcoding://construct?path=src%2Fapp%2Ffiles.rs%3A%3AFileFrame%3A%3Apaint_node),
one function per step, in the old paint order. The marks under the code are in
`files/code.rs`.

The one change in logic: `FileFrame` only borrows the state, but the CST tint
needed `&mut`. `CstPanelState::tint_items` is now `refresh_tint` plus `tint`,
and `draw_file_nodes` refreshes the tints of
[tinted_files](spatialcoding://construct?path=src%2Fapp%2Ffiles.rs%3A%3AFileFrame%3A%3Atinted_files)
before it paints. Check that `shows_tint` gives the same set of files the two
paint sites used to tint: the far block and the code area.

- `src/app/files.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/app/files.rs::FileFrame`
- `src/app/files.rs::impl FileFrame::tinted_files()`
- `src/app/files.rs::impl FileFrame::paint_node()`
- `src/app/files.rs::impl FileFrame::paint_far_block()`
- `src/app/files.rs::shows_tint()`
- `src/app/files/code.rs::impl FileFrame::paint_code_area()`
- `src/app/files/code.rs::impl FileFrame::paint_edge_highlights()`
- `src/app/files/code.rs::impl FileFrame::paint_trace_site()`
- `src/app/files/code.rs::paint_marked_range()`
- `src/ui/cst_panel.rs::impl CstPanelState::tint_items()`
- `src/ui/cst_panel.rs::impl CstPanelState::refresh_tint()`
- `src/ui/cst_panel.rs::impl CstPanelState::tint()`

## Wires and picking

The two closures that `draw_edges` handed to the wire renderer are now the
named functions
[name_rect](spatialcoding://construct?path=src%2Fapp%2Fedges.rs%3A%3Aname_rect)
and `projected_anchor`. The dimming of wires while a symbol is active moved
into `symbol_dim`. In picking, `mapped_token` and `hover_token` share
`code_column_at`.

- `src/app/edges.rs::impl SpatialCodingApp::draw_edges()`
- `src/app/edges.rs::impl SpatialCodingApp::symbol_dim()`
- `src/app/edges.rs::name_rect()`
- `src/app/edges.rs::projected_anchor()`
- `src/app/picking.rs::impl SpatialCodingApp::code_column_at()`
- `src/app/picking.rs::impl SpatialCodingApp::hover_token()`
