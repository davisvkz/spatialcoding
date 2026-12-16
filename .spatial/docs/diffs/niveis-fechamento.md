# Levels leftovers: titles and wire widths from the tokens, the design's flow chevrons, a bridge's middle near the pointer

Four numbers of the semantic levels were written where they were used and
differed from the reference. The title sizes and the wire widths are now
read from the design tokens, the flow marks of a wire being read are the
design's chevrons, and the hidden middle of a bridge comes up as the pointer
nears it (TASK-139.7, decision-196).

## Title sizes

[LevelGeometry](spatialcoding://construct?path=src%2Fui%2Ftokens.rs%3A%3ALevelGeometry&excerpt=scope_title)
has the size of a scope card's name and of a file's name in the design's
pixels, before the level scale; `scope_title_px` and `file_title_px` give the
size on the screen, with a floor. The card, the file title of Module and
Code and the file card of Architecture and Package read them. At Module a
card's name is now 9 px up to zoom 1.0.

- `src/ui/tokens.rs::LevelGeometry`
- `src/ui/tokens.rs::impl LevelGeometry::scope_title_px()`
- `src/ui/tokens.rs::impl LevelGeometry::file_title_px()`
- `src/canvas/semantic.rs::paint_card()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/app.rs::impl SpatialCodingApp::draw_semantic_file_card()`

## Wire widths and flow chevrons

`STROKE_PX` and `DENSE_STROKE_PX` are the tokens `WIRE_WIDTH` and
`WIRE_WIDTH_DENSE`.
[flow_chevron](spatialcoding://construct?path=src%2Fedges%2Fwires.rs%3A%3Aflow_chevron)
builds a mark with two arms of 10 px at 40 degrees from the wire; the arrow
head at the end of a wire is unchanged.

- `src/edges/wires.rs::flow_chevron()`
- `src/edges/wires.rs::flow_marks()`

## The middle of a bridge

[paint_wires](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Apaint_wires&excerpt=bridge_middle_alpha)
draws the hidden middle dashed, as opaque as
[bridge_middle_alpha](spatialcoding://construct?path=src%2Fedges%2Fwires.rs%3A%3Abridge_middle_alpha)
says for the distance from the pointer: 0.29 on it, nothing from 60 px. With
the pointer on one of the two ends it is drawn at 0.29. Before, it showed
only then, at 0.7.

- `src/edges/wires.rs::bridge_middle_alpha()`
- `src/edges/renderer.rs::paint_wires()`

## Tests

- `src/ui/tokens.rs::tests::title_sizes_are_the_designs_times_the_level_scale_with_a_floor()`
- `src/edges/wires.rs::tests::a_flow_chevron_has_ten_pixel_arms_at_forty_degrees()`
- `src/edges/wires.rs::tests::the_middle_of_a_bridge_fades_in_as_the_pointer_nears_it()`
- `src/edges/wires.rs::tests::the_wire_widths_are_the_design_tokens()`
- `tests/e2e/canvas.rs::the_middle_of_a_bridge_shows_as_the_pointer_nears_it()`
