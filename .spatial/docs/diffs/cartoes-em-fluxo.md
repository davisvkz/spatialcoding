# Cards flow in rows at their own width, at Code and at Module

Code paired at most two sibling cards in equal halves, and Module was a
two-column grid stretched into the file, so a card was far wider or taller
than what it held. On the Etchpad's frames a card is as wide as its content
(240 px at least) and the cards of a container go in rows that wrap. One
packer now lays out both levels (TASK-139.4, decision-187). The file keeps
its width and its place.

## What a card asks for

[natural_widths](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Anatural_widths)
goes from the leaves up. A leaf asks for the wider of its title and its
widest line plus the insets, a container for the wider of its own content
and its children side by side, and no card for less than
`MIN_SCOPE_WIDTH`. A `Measure` says what the level makes of it: `Code` reads
the lines, `Module` reads only the titles.

- `src/canvas/semantic.rs::natural_widths()`
- `src/canvas/semantic.rs::Measure`
- `src/canvas/semantic.rs::impl Measure::title_advance()`
- `src/canvas/semantic.rs::scope_children()`

## Rows that wrap

[place](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3APacking%3A%3Aplace)
gives each child the width it asked for, never more than the inside of its
parent, beside the last card when it fits and under the row when it does
not; a row is aligned at the top and a card is not stretched to the height
of its neighbour. A run of the parent's own lines ends the row
([place_rows](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3APacking%3A%3Aplace_rows)
calls [end_row](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3AFlow%3A%3Aend_row)),
and a blank line that takes no room sits under the row being filled, so the
rows stay in source order from top to bottom.

- `src/canvas/semantic.rs::Packing`
- `src/canvas/semantic.rs::impl Packing<'_>::place()`
- `src/canvas/semantic.rs::impl Packing<'_>::place_rows()`
- `src/canvas/semantic.rs::Flow`
- `src/canvas/semantic.rs::impl Flow::end_row()`
- `src/canvas/semantic.rs::impl Flow::close_well()`

## The Module map

`Tiles` and `arrange_tiles` are gone.
[CardLayout::module](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACardLayout%3A%3Amodule)
runs the same packer with title-only widths. A line of code takes a fraction
of a row there, the same for the whole file and the largest (between 0.1 and
1) that keeps the map no taller than the Code layout: the wells become bars
whose height says how long the code is, a container has a header bar and a
footer bar, and the map is drawn in the box the file has at every level.
Module cards are now projected like Code cards
([project_card](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ACardArea%3A%3Aproject_card)),
and [paint](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3ASemanticCache%3A%3Apaint)
paints the wells at both levels.

- `src/canvas/semantic.rs::CardLayout`
- `src/canvas/semantic.rs::impl CardLayout::code()`
- `src/canvas/semantic.rs::impl CardLayout::module()`
- `src/canvas/semantic.rs::impl CardLayout::new()`
- `src/canvas/semantic.rs::impl CachedFile::layout()`
- `src/canvas/semantic.rs::impl CachedFile::new()`
- `src/canvas/semantic.rs::impl SemanticCache::prepare()`
- `src/canvas/semantic.rs::impl SemanticCache::paint()`
- `src/canvas/semantic.rs::impl SemanticCache::tile_for_line()`
- `src/canvas/semantic.rs::impl CardArea::project_card()`

## Tests

The packer has unit tests in `src/canvas/semantic.rs`
(`cards_flow_in_rows_at_their_own_width_and_wrap`,
`a_card_is_never_wider_than_its_parent`,
`module_cards_use_the_same_packing_without_code_widths`,
`a_long_file_cut_short_has_cards_only_for_the_lines_it_shows`). Four
end-to-end tests assumed that a method is alone on its row or that a Module
card spans its file, and now find a card by the stripes beside its code.
The baselines of the levels were rewritten. The two of Classic were
rewritten with them and differ only by anti-aliasing noise (under one pixel
in all).

- `tests/e2e/canvas.rs::a_function_card_has_a_stripe_on_both_edges_a_field_on_the_left_and_a_type_none()`
- `tests/e2e/canvas.rs::a_constructor_is_hatched_over_its_whole_card()`
- `tests/e2e/canvas.rs::a_very_long_wire_shows_only_its_two_ends()`
- `tests/e2e/canvas.rs::semantic_module_edge_ends_inside_the_destination_file_on_its_scope_card()`
