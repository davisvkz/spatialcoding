# The trace tray looks and highlights like the Etchpad's

The trace tray worked as the Etchpad's does but did not look like it: it was a
bottom panel as wide as the window, framed in teal, with a tree of text rows,
and the canvas painted gold every wire between the traced construct and the
open column. In the Etchpad (replays D7 and D10) the tray is a neutral card
that floats over the canvas, every construct is a card, each earlier step of
the trail is a column, and gold is only the trail.

This round makes the tray follow that design and makes the canvas highlight
the trace in the demo's model, without four flaws of the demo's highlight:
marks that lag or stay from the step before, a canvas that ignores the
relative focus, dimming that is not consistent, and wires that are spurious
or drawn twice (TASK-143, decision-200 to 203).

## The tray floats over the canvas

[draw](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fmod.rs%3A%3Adraw)
takes the canvas rect of the frame from the app and draws the tray in an
`egui::Area` over it.
[place](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fmod.rs%3A%3Aplace)
says where: 12 px in, centered, as wide as the columns came out, a third of
the canvas high until resized; the whole canvas when maximized, the header
alone when minimized. The handle on the top edge resizes it.

The canvas never changes size. The app keeps the tray's rect in `AppState`:
[under_tray](spatialcoding://construct?path=src%2Fstate.rs%3A%3AAppState%3A%3Aunder_tray)
stops the canvas from reading the pointer there, and
[above_tray](spatialcoding://construct?path=src%2Fstate.rs%3A%3AAppState%3A%3Aabove_tray)
gives the part of the canvas the minimap, the legend, the hints and "go to"
may use.

- `src/ui/trace_tray/mod.rs::draw()`
- `src/ui/trace_tray/mod.rs::place()`
- `src/ui/trace_tray/mod.rs::docked_height()`
- `src/ui/trace_tray/mod.rs::backdrop()`
- `src/ui/trace_tray/mod.rs::handle()`
- `src/state.rs::impl AppState::above_tray()`
- `src/state.rs::impl AppState::under_tray()`
- `src/app.rs::impl SpatialCodingApp::draw_canvas()`
- `src/app.rs::impl SpatialCodingApp::draw_canvas_overlays()`
- `src/workspace.rs::pan_to_line()`

## Header and options

One row with `TRACE`, bordered back and forward, the history as `3/3` and
three pills; under it the options, always in view, in a row that wraps. The
Options menu is gone. A new tray starts as replay D7 does: Order Access and
Connected Folded.

- `src/ui/trace_tray/mod.rs::header()`
- `src/ui/trace_tray/mod.rs::tools()`
- `src/ui/trace_tray/mod.rs::choice()`
- `src/ui/trace_tray/mod.rs::step_button()`
- `src/ui/trace_tray/mod.rs::pill_button()`
- `src/trace/mod.rs::Options`

## Colors measured on the design

egui premultiplies a translucent color in linear space, so a faint wash
measured on a web page came out about three times too bright.
[css_alpha](spatialcoding://construct?path=src%2Fui%2Ftokens.rs%3A%3Acss_alpha)
composites as a browser does; every translucent color of the tray uses it.

- `src/ui/tokens.rs::css_alpha()`
- `src/ui/tokens.rs::impl Callout::hover_colors()`

## The exploration and its columns

[columns](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fcolumn.rs%3A%3Acolumns)
lays out the steps of the trail, then
[exploration](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fcolumn.rs%3A%3Aexploration):
a cyan frame around the traced construct, the gutter and the open column.
The traced construct has a bar (the `Exploring` chip, the button of the other
side with its count and key, "go to"). Directories and files are frames, and
every caller or dependency is a card.

The picked card is open in the dashed teal slot of the relative focus, with a
tab that lets go of it and a button that follows it. The notice above the
members has a **Filter**: off, every member is listed and the row stays
picked
([set_filter](spatialcoding://construct?path=src%2Ftrace%2Fmod.rs%3A%3ATraceState%3A%3Aset_filter),
read by
[visible_members](spatialcoding://construct?path=src%2Ftrace%2Fmod.rs%3A%3Avisible_members)).

- `src/ui/trace_tray/column.rs::columns()`
- `src/ui/trace_tray/column.rs::exploration()`
- `src/ui/trace_tray/column.rs::primary_bar()`
- `src/ui/trace_tray/column.rs::go_to()`
- `src/ui/trace_tray/column.rs::members_notice()`
- `src/ui/trace_tray/column.rs::breadcrumb()`
- `src/ui/trace_tray/column.rs::primary_column()`
- `src/ui/trace_tray/column.rs::connected_column()`
- `src/ui/trace_tray/column.rs::group_frame()`
- `src/ui/trace_tray/column.rs::connected_card()`
- `src/ui/trace_tray/column.rs::item_card()`
- `src/ui/trace_tray/column.rs::gutter()`
- `src/ui/trace_tray/column.rs::fixed()`
- `src/trace/mod.rs::Frame`
- `src/trace/mod.rs::impl TraceState::set_filter()`
- `src/trace/mod.rs::visible_members()`
- `src/trace/actions.rs::filter()`

## Earlier steps of the trail are columns

Each other step is a column: `TRACE · UPSTREAM` or `DOWNSTREAM` by the way the
step was taken, "go to", and the step's card on a hatched surface with the
place that leads to the next step marked.
[Worked](spatialcoding://construct?path=src%2Ftrace%2Fview.rs%3A%3AWorked)
keeps those places (`steps`), and the places of the rows of an open column
(`rows`), so the cards and the ribbons do not work them out each frame.

- `src/ui/trace_tray/column.rs::entry_column()`
- `src/ui/trace_tray/column.rs::hatch()`
- `src/ui/trace_tray/column.rs::location()`
- `src/trace/view.rs::Worked`
- `src/trace/view.rs::work_out()`

## Cards, ribbons and callouts

A tray card has a one-line title with the fold chevron on the left and no
line numbers. Each call site in it is a
[Site](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fcard.rs%3A%3ASite):
its row is washed and edged in the color of its ribbon, the used name is
underlined and has a callout box that a click reads.

[Emphasis](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fribbon.rs%3A%3AEmphasis)
holds the design's four ribbons: gold between two steps, teal for the place
read under the relative focus, the wires' colors for an open column, grey for
the rest.
[links_of](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fcolumn.rs%3A%3Alinks_of)
decides which links have ribbons and
[paint](spatialcoding://construct?path=src%2Fui%2Ftrace_tray%2Fribbon.rs%3A%3Apaint)
draws them, with chevrons that point the way of the call.

- `src/ui/trace_tray/card.rs::Site`
- `src/ui/trace_tray/card.rs::Card`
- `src/ui/trace_tray/card.rs::Drawn`
- `src/ui/trace_tray/card.rs::draw()`
- `src/ui/trace_tray/card.rs::paint_trace_ring()`
- `src/ui/trace_tray/ribbon.rs::Emphasis`
- `src/ui/trace_tray/ribbon.rs::Group`
- `src/ui/trace_tray/ribbon.rs::mesh()`
- `src/ui/trace_tray/ribbon.rs::chevrons()`
- `src/ui/trace_tray/ribbon.rs::paint()`
- `src/ui/trace_tray/column.rs::links_of()`
- `src/ui/trace_tray/column.rs::card_for()`
- `src/ui/trace_tray/column.rs::read_picked()`

## The canvas highlights the trace by one rule

[CanvasTrace](spatialcoding://construct?path=src%2Ftrace%2Factions.rs%3A%3ACanvasTrace)
now carries the links of the trail, the callers and the dependencies of the
traced construct, the picked row and the members that take part.
[lit](spatialcoding://construct?path=src%2Ftrace%2Factions.rs%3A%3ACanvasTrace%3A%3Alit)
gives the pairs of ends to light: every neighbour, or with a row picked the
one pair it makes, each pair once.

[wire_tone](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Awire_tone)
is the one rule for a wire: with the tray open the trail is gold, a lit wire
and the wire under the pointer keep their colors, and every other wire is
grey whatever is selected. Cards, files and folder cards with nothing of the
trace are veiled. The marks come from the tray as it is in the same frame
([worked](spatialcoding://construct?path=src%2Ftrace%2Fview.rs%3A%3Aworked)),
so a step leaves nothing of the step before.

- `src/trace/actions.rs::CanvasTrace`
- `src/trace/actions.rs::impl CanvasTrace::lit()`
- `src/trace/actions.rs::impl CanvasTrace::neighbours()`
- `src/trace/actions.rs::impl CanvasTrace::lines_of()`
- `src/trace/actions.rs::impl CanvasTrace::nodes()`
- `src/trace/actions.rs::canvas_of()`
- `src/trace/view.rs::worked()`
- `src/edges/renderer.rs::WireContext`
- `src/edges/renderer.rs::WireMarks`
- `src/edges/renderer.rs::WireTone`
- `src/edges/renderer.rs::wire_tone()`
- `src/app.rs::impl SpatialCodingApp::wire_context()`

## Tests

`tests/e2e/trace_tray.rs` has one regression test for each flaw that was not
copied, and tests for the floating tray, the step columns, the slot of the
picked row and the ribbons. The image baselines `etchpad_trace_tray` and
`etchpad_trace_canvas` were written again and `etchpad_trace_trail` is new.

- `tests/e2e/trace_tray.rs::following_a_step_leaves_no_mark_of_the_step_before_on_the_canvas()`
- `tests/e2e/trace_tray.rs::the_relative_focus_narrows_the_canvas_to_the_picked_row_and_what_it_touches()`
- `tests/e2e/trace_tray.rs::what_is_not_of_the_trace_is_quiet_by_one_rule_and_closing_clears_it()`
- `tests/e2e/trace_tray.rs::a_pair_of_ends_is_lit_once_and_an_overlay_lights_nothing()`
- `tests/e2e/trace_tray.rs::the_canvas_under_the_tray_is_out_of_reach_and_its_corners_move_above_it()`
- `tests/e2e/trace_tray.rs::the_steps_of_the_trail_are_columns_joined_by_gold_ribbons()`
- `tests/e2e/trace_tray.rs::the_picked_row_has_its_slot_and_a_click_on_a_callout_reads_that_call_site()`
