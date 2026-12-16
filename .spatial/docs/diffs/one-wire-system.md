# One wire system: no cycle wires, and pinned symbols' wires join the painter

The canvas had two wire systems. Dependency wires came in three kinds: direct,
bridge, and a red-ended cycle loop for uses that go back. The links of a pinned
symbol to its tokens had curves of their own, filled triangles, and no hover,
merge, spread or bridge. TASK-162 leaves one system. A use that goes back is an
ordinary direct wire, an S from the right side to the left side
(decision-218). Pinned symbols' wires are `Wire` values painted by the same
painter, in their roles' colors (decision-219).

## One wire value, one painter

Start with [Wire](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3AWire),
the value that replaced the private `WireJob`. Its new marks are `pinned`, a
`strength` cap and a target `word`. The old `draw_edges` is split in two:
[collect_wires](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Acollect_wires)
builds the wires of the dependency edges, and
[paint_wires](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Apaint_wires)
merges, spreads, hit-tests and paints any wire. Check
[wire_tone](spatialcoding://construct?path=src%2Fedges%2Frenderer.rs%3A%3Awire_tone):
a pinned wire is always read in its own color, even while tracing.

- `src/edges/renderer.rs::Wire`
- `src/edges/renderer.rs::impl Wire::pinned()`
- `src/edges/renderer.rs::collect_wires()`
- `src/edges/renderer.rs::paint_wires()`
- `src/edges/renderer.rs::merge_wires()`
- `src/edges/renderer.rs::wire_tone()`
- `src/edges/renderer.rs::WireMarks`
- `src/edges/renderer.rs::paint_wire()`
- `src/edges/renderer.rs::target_name()`

## No cycle kind

[classify](spatialcoding://construct?path=src%2Fedges%2Fwires.rs%3A%3Aclassify)
lost its cycle flag, so `WireKind` is now only Direct or Bridge. The loop
path, its lanes, its red end color and the construct-cycle detection in
`RelationIndex` are deleted, since only the cycle wire read them. The layout's
own cycle breaking is untouched.

- `src/edges/wires.rs::WireKind`
- `src/edges/wires.rs::classify()`
- `src/edges/wires.rs::WireColors`
- `src/analysis/relations.rs::RelationIndex`
- `src/ui/tokens.rs::Tokens`

## Pinned symbols' wires

[token_wires](spatialcoding://construct?path=src%2Fui%2Fpin_overlay.rs%3A%3Atoken_wires)
turns the token marks into wires. A wire leaves the source token by the side
that faces its target and is capped at the role's alpha. The app adds these
wires to the layer above the nodes in
[draw_edges](spatialcoding://construct?path=src%2Fapp%2Fedges.rs%3A%3ASpatialCodingApp%3A%3Adraw_edges),
after the nodes have marked the tokens. The pills stay in `paint_pills`.

- `src/ui/pin_overlay.rs::token_wires()`
- `src/ui/pin_overlay.rs::paint_pills()`
- `src/ui/pin_overlay.rs::PinMark`
- `src/ui/pin_overlay.rs::paint_node()`
- `src/app/edges.rs::impl SpatialCodingApp::draw_edges()`
- `src/app/canvas.rs::impl SpatialCodingApp::paint_layers()`

## Legend

The Cycle sample is replaced by a Pinned symbol sample.

- `src/ui/legend.rs::Sample`
- `src/ui/legend.rs::paint_sample()`

## Tests

A backwards use is now a cubic S and never a polyline. A ring of constructs
draws ordinary wires. Pinned wires are found by their role color, end in the
open chevron and are named under the pointer. A lit backwards wire now has
flow marks, so the counts of bright arrow heads skip the thin marks.

- `tests/e2e/canvas.rs::backwards_dependencies_are_a_direct_wire_out_the_right_and_in_from_the_left()`
- `tests/e2e/canvas.rs::a_wire_that_goes_back_is_an_s_in_the_normal_colors()`
- `tests/e2e/canvas.rs::constructs_in_a_ring_are_ordinary_wires_and_none_is_a_loop()`
- `tests/e2e/canvas.rs::assert_backwards_s()`
- `tests/e2e/canvas.rs::wire_polylines()`
- `tests/e2e/canvas.rs::bright_edges()`
- `tests/e2e/pins.rs::a_pinned_symbols_wires_are_wires_of_the_one_system()`
- `tests/e2e/common.rs::role_colored()`
