# A Code card holds its lines in wells, begins at its doc comments and has no line numbers

On the Etchpad's frames a container has a header well, its child cards on its
own fill and a footer well; doc comments are inside the card; there are no
line numbers and no rows for the blank lines between cards. Here a card was
one well from the title down, its doc comments sat above it as loose rows,
and every line had a number (TASK-139.3, decision-185 and decision-186).

## Where a card begins

A block keeps `start`, the declaration line it is known by, and gains
`lead`, the first line of its doc comments and attributes, read from its
construct in
[CachedFile::new](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACachedFile%3A%3Anew)
and stopped at a blank line.
[complete_children](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACodePacking%3A%3Acomplete_children)
hands each child its lead, so the lines above the declaration are placed
inside the card.

- `src/canvas/semantic.rs::Block`
- `src/canvas/semantic.rs::impl CachedFile::new()`
- `src/canvas/semantic.rs::impl CodePacking<'_>::complete_children()`
- `src/canvas/semantic.rs::impl SemanticCache::tile_for_line()`

## Wells and blank lines

[place](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACodePacking%3A%3Aplace)
fills a card through a `Flow`, and
[place_rows](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACodePacking%3A%3Aplace_rows)
gives a run of the card's own lines their rows and records the well they
make. A blank line of the file or of a container gets a row of no height
and ends the well; inside a function it keeps its row. A const or a static
(`anon`) gets no title rows: its card is its well.

- `src/canvas/semantic.rs::CodeLayout`
- `src/canvas/semantic.rs::Flow`
- `src/canvas/semantic.rs::impl CodePacking<'_>::place()`
- `src/canvas/semantic.rs::impl CodePacking<'_>::place_rows()`
- `src/canvas/semantic.rs::impl CodePacking<'_>::can_pair()`
- `src/canvas/semantic.rs::impl Flow::close_well()`
- `src/canvas/semantic.rs::impl SemanticCache::extra_rows()`

## Painting

[paint_card](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Apaint_card)
paints the wells of the card over its fill in place of one well under the
title, and an anon block as a neutral well. The file's own wells are painted
first.

- `src/canvas/semantic.rs::paint_card()`
- `src/canvas/semantic.rs::paint_well()`
- `src/canvas/semantic.rs::impl SemanticCache::paint()`

## No gutter, and bars that follow the cards

The code starts 8 px inside its row and no number is painted. Zoomed out
below 30%, the Code level drew the Classic bars over the cards; they now
follow the rows of the cards, with the per-token painting shared with Classic.

- `src/canvas/semantic.rs::impl CodeRows<'_>::text_origin()`
- `src/app.rs::paint_projected_code()`
- `src/app.rs::paint_projected_bars()`
- `src/app.rs::line_bars()`
- `src/app.rs::draw_code_bars()`

## Tests

- `src/canvas/semantic.rs::tests::a_card_starts_at_its_doc_comments_and_attributes()`
- `src/canvas/semantic.rs::tests::a_container_has_a_header_well_and_a_footer_well_with_its_cards_between()`
- `src/canvas/semantic.rs::tests::blank_lines_between_cards_take_no_room_and_stay_inside_a_body()`
- `src/canvas/semantic.rs::tests::a_const_is_a_well_without_a_title_and_use_lines_are_a_well_of_the_file()`
- `src/canvas/semantic.rs::tests::a_line_of_a_card_reaches_its_tile_from_the_doc_comment_on()`
- `tests/e2e/canvas.rs::code_at_a_semantic_level_has_no_line_numbers()`
- `tests/e2e/canvas.rs::zoomed_out_code_bars_follow_the_cards()`
