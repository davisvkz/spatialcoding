# Four-level canvas: wire and interaction verification

The Classic removal changed how file cards, wire paths and projected source rows
appear. This round updates the end-to-end checks to verify those four supported
levels rather than expect Classic paint shapes; it also fixes grid and port
regressions exposed by the tests.

## Canvas paint and wire endpoints

Read [draw_canvas](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_canvas)
first: it now passes the saved grid setting to the background painter.
[draw_ports](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_ports)
paints connected line ports alongside the wire geometry.

- `src/app.rs::impl SpatialCodingApp::draw_canvas()`
- `src/app.rs::impl SpatialCodingApp::draw_ports()`
- `tests/e2e/canvas.rs::optional_dot_grid_respects_the_saved_setting_at_code_level()`
- `tests/e2e/canvas.rs::zoomed_out_code_wires_end_on_projected_scope_cards()`

## Selection and asynchronous answers

Canvas tests select a file in card padding, distinguish a declaration from a
same-named use, and step frames instead of requiring an indexing worker to
stop repainting. Search and LSP tests wait for answers only where they use them.

- `tests/e2e/common.rs::click_at()`
- `tests/e2e/canvas.rs::painted_token_rect()`
- `tests/e2e/pins.rs::pinned_at()`
- `tests/e2e/search_panel.rs::arrows_move_the_active_result_and_enter_opens_it()`
- `tests/e2e/cst_panel.rs::select_and_open_cst()`

## Folder and inspector expectations

The checks count both Direct curves and Cycle paths, inspect folder boxes and
names from semantic cards, and verify shared reference-filter state.

- `tests/e2e/folders_panel.rs::painted_wires()`
- `tests/e2e/sidebar_right.rs::reference_visibility_controls_update_the_shared_graph_policy()`
