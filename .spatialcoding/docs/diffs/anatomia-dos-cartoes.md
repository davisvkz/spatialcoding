# A card's title, stripes and hatching follow the Etchpad's frames

Beside the reference frames a card of the semantic levels differed in four
things that are only paint: the name was in the hue's color, every card had a
left stripe, a constructor was hatched on its title only, and a trait impl
said `impl` (TASK-139.2, decision-184).

## Which edges have a stripe

[StripeSides::of](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3AStripeSides%3A%3Aof)
answers from the kind: both edges for a function or a method, the left for a
field or a variant, none for a container.
[paint_stripe](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Apaint_stripe)
paints the sides it is given, and `insets` is the room they take, which the
well and the title leave free.

- `src/canvas/card_style.rs::StripeSides`
- `src/canvas/card_style.rs::impl StripeSides::of()`
- `src/canvas/card_style.rs::impl StripeSides::insets()`
- `src/canvas/card_style.rs::paint_stripe()`

## The hatching of a constructor

[paint_hatch](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Apaint_hatch)
now falls to the right with its period measured across the stripes, in
[hatch_color](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Ahatch_color):
the hue's stroke color at alpha 0.14, which is what the frame measures.
[paint_card](spatialcoding://construct?path=src%2Fcanvas%2Fsemantic.rs%3A%3Apaint_card)
paints it over the whole card before the well, so the code stays on its dark
ground.

- `src/canvas/card_style.rs::paint_hatch()`
- `src/canvas/card_style.rs::hatch_color()`
- `src/canvas/semantic.rs::paint_card()`

## The title

The name is near white and the kind keeps the hue.
[title_of](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Atitle_of)
gives the word and the glyph: `constructor` and a hammer for a function called
`new`, and
[ConstructKind::title](spatialcoding://construct?path=src%2Fmodel%2Fconstruct.rs%3A%3AConstructKind%3A%3Atitle)
says `trait impl` for a trait impl. `label()` still says `impl`, because blocks
are matched to constructs by that word.

- `src/model/construct.rs::impl ConstructKind::title()`
- `src/canvas/card_style.rs::title_of()`
- `src/canvas/card_style.rs::constructor_named()`
- `src/canvas/card_style.rs::impl HeaderLabel::of()`
- `src/canvas/card_style.rs::paint_header()`
- `src/ui/icons.rs::KIND_CONSTRUCTOR`

## The tray, the Structure panel and the file fold

The trace tray's card uses the same stripes, hatching and title, and a row of
the Structure panel the same word. The fold of a file card has a grey of its
own.

- `src/ui/trace_tray/card.rs::draw()`
- `src/ui/structure_panel.rs::draw()`
- `src/canvas/scope_palette.rs::file_fold()`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`

## Tests

- `src/canvas/card_style.rs::tests::a_trait_impl_is_titled_trait_impl()`
- `src/canvas/card_style.rs::tests::callables_have_a_stripe_on_both_sides_and_fields_on_the_left()`
- `src/canvas/card_style.rs::tests::the_hatch_is_the_stroke_color_at_the_design_alpha()`
- `tests/e2e/canvas.rs::a_function_card_has_a_stripe_on_both_edges_a_field_on_the_left_and_a_type_none()`
- `tests/e2e/canvas.rs::a_constructor_is_hatched_over_its_whole_card()`
- `tests/e2e/canvas.rs::a_card_name_is_near_white_and_its_kind_keeps_the_hue()`
