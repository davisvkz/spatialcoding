# At Classic the pointer marks the word under it and names the region under it

With Query On Hover off, the reference still shows where the pointer is: a
pale blue band on the row and a rectangle on the token, and zoomed out a
white outline around the CST region with its symbol's name. SpatialCoding
painted a white band only. Nothing here asks a language server (TASK-138.7,
decision-194).

## The word under the pointer

[word_under](spatialcoding://construct?path=src%2Fapp.rs%3A%3Aword_under)
finds the word by measuring the painted spans, so the mark is on the letters
at any zoom, also at the end of a long line. The band and the mark are
painted in
[draw_file_nodes](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_file_nodes&excerpt=classic%3A%3Ahover_band).

- `src/app.rs::word_under()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/canvas/classic.rs::hover_band()`
- `src/canvas/classic.rs::hover_token()`

## The region under the pointer

[paint_cst_tint](spatialcoding://construct?path=src%2Fapp.rs%3A%3Apaint_cst_tint&excerpt=hovered%20%3D%20Some)
returns the innermost painted region under the pointer.
[region_hover](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Aregion_hover)
outlines it and writes the name in a pill that
[region_pill](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Aregion_pill)
keeps on screen.

- `src/app.rs::paint_cst_tint()`
- `src/canvas/classic.rs::region_hover()`
- `src/canvas/classic.rs::region_pill()`
- `src/canvas/classic.rs::region_outline()`

## The name of a region, worked out once

[region_name](spatialcoding://construct?path=src%2Fanalysis%2Fsymbol_mapping.rs%3A%3Aregion_name)
finds the node by its kind and start, so the name belongs to the region and
never to what encloses it. It parses the file, so
[CstPanelState::region_name](spatialcoding://construct?path=src%2Fui%2Fcst_panel.rs%3A%3ACstPanelState%3A%3Aregion_name)
keeps the answer per region and content.

- `src/analysis/symbol_mapping.rs::region_name()`
- `src/ui/cst_panel.rs::impl CstPanelState::region_name()`
- `src/ui/cst_panel.rs::impl CstPanelState::region_lookups()`
- `src/ui/cst_panel.rs::TintItem`

## Tests

The level-buttons test stepped into a language server answer now and then;
it steps frames after its clicks on symbols.

- `tests/e2e/canvas.rs::hovering_an_identifier_marks_the_token_without_asking_the_server()`
- `tests/e2e/cst_panel.rs::hovering_a_tinted_region_zoomed_out_outlines_it_and_names_its_symbol()`
- `tests/e2e/snapshots.rs::classic_hover_token()`
- `tests/e2e/snapshots.rs::classic_hover_region()`
- `tests/e2e/canvas.rs::semantic_canvas_level_buttons_zoom_around_the_canvas_center()`
- `src/analysis/symbol_mapping.rs::tests::a_region_is_named_by_what_it_declares_and_never_by_what_encloses_it()`
