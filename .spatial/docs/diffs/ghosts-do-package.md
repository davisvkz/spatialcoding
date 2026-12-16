# Package ghosts follow the Module cards, two levels deep, with no names

At Package a file showed one full-width ghost per top-level construct,
stacked by line counts, with the construct's name. On the Etchpad's frames a
file's ghosts are its nodes at their own place, an impl holds the ghosts of
its methods, imports are lines 1 to 2 px tall and nothing is written in a
ghost (TASK-139.5, decision-188, which supersedes the ghost-name sentence of
decision-138).

## The shapes the ghosts are made from

[module_shapes](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ASemanticCache%3A%3Amodule_shapes)
gives the Module cards of a file, each with its hue and how many cards it is
inside, and the wells of the file. `SemanticCache::top_level` and the field
behind it are gone.

- `src/canvas/semantic.rs::impl SemanticCache::module_shapes()`
- `src/canvas/ghosts.rs::CardShape`
- `src/canvas/semantic.rs::impl CachedFile::new()`

## Placing them

[package_ghosts](spatialcoding://construct?path=src%2Fcanvas%2Fghosts.rs%3A%3Apackage_ghosts)
replaces `construct_ghosts`. It maps the rows of the file's body onto the
body of the file card: a rectangle for each card as deep as `GHOST_DEPTH`, a
strip for a well of the file and for a card with no hue, and nothing for a
card under `MIN_GHOST` on a side, nor for the cards inside it.

- `src/canvas/ghosts.rs::package_ghosts()`
- `src/canvas/ghosts.rs::ConstructGhost`
- `src/canvas/ghosts.rs::GHOST_DEPTH`
- `src/canvas/ghosts.rs::MIN_GHOST`
- `src/canvas/ghosts.rs::STRIP_HEIGHT`

## Painting, and the title of a file

[draw_construct_ghosts](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_construct_ghosts)
paints the ghosts and no text.
[draw_semantic_file_card](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_semantic_file_card)
gives the card a title band, and
[paint_file_header](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Apaint_file_header)
writes it at every semantic level: the file icon, the name and the word
`file`, where the text `name · file` was. The card levels call it from
[draw_file_nodes](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_file_nodes).

- `src/app.rs::impl SpatialCodingApp::draw_construct_ghosts()`
- `src/app.rs::impl SpatialCodingApp::draw_semantic_file_card()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/canvas/card_style.rs::paint_file_header()`

## Tests

- `tests/e2e/canvas.rs::package_ghosts_follow_the_module_cards_two_levels_deep_without_names()`
- `tests/e2e/canvas.rs::semantic_canvas_level_buttons_zoom_around_the_canvas_center()`
