# Classic leftovers: reference alphas, bars in world units, a search fill at L5

Three small differences from the reference that were left after the Classic
round. The tint and the selection border had the right numbers and the wrong
compositing, and came out several times brighter; bars lost two screen
pixels where the reference takes two world pixels; and a file with a search
result was not filled at the farthest level (TASK-138.8, decision-195).

## Alphas as the reference's page composites them

[paint_cst_tint](spatialcoding://construct?path=src%2Fapp.rs%3A%3Apaint_cst_tint&excerpt=css_rgba%28r%2C%20g%2C%20b)
builds its fills and borders with `css_rgba`, and so does the selection
border of the Classic look.

- `src/app.rs::paint_cst_tint()`
- `src/canvas/look.rs::CanvasLook`
- `src/canvas/look.rs::css_rgba()`

## Bars

[draw_code_bars](spatialcoding://construct?path=src%2Fapp.rs%3A%3Adraw_code_bars&excerpt=2.0%20%2A%20zoom)
takes two world pixels off the line.

- `src/app.rs::draw_code_bars()`

## The search fill

At L5 a file with a result of the open Search panel is filled in amber,
after the selection and change fills.

- `src/app.rs::semantic_found()`
- `src/state.rs::impl AppState::search_hit_files()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`

## Tests

- `tests/e2e/canvas.rs::classic_bars_are_two_world_pixels_shorter_than_the_line()`
- `tests/e2e/search_panel.rs::a_file_with_a_search_result_is_filled_at_the_farthest_level()`
- `tests/e2e/canvas.rs::classic_nodes_are_square_one_pixel_boxes_on_the_reference_background()`
