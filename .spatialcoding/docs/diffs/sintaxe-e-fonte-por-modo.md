# Classic code is GitHub Dark in egui's monospace; the color of a span is chosen when it is painted

Code Canvas paints code in GitHub Dark with a plain monospace font, and the
Etchpad has a palette and a font of its own. The highlighters baked the
Etchpad's colors into the cached spans, so Classic showed them too. A span now
records what it is and the painter asks the palette of its canvas mode for the
color, so changing the mode highlights nothing again and the trace tray keeps
its colors (TASK-138.2, decision-182 and decision-183).

## What a span is

[TokenClass](spatialcoding://construct?path=src%2Fhighlight%2Fpalette.rs%3A%3ATokenClass)
lists the classes, a
[Paint](spatialcoding://construct?path=src%2Fhighlight%2Fpalette.rs%3A%3APaint)
is a class or the fixed color the fallback highlighter gave, and
[SyntaxPalette::color](spatialcoding://construct?path=src%2Fhighlight%2Fpalette.rs%3A%3ASyntaxPalette%3A%3Acolor)
turns one into a color. The Etchpad colors are the ones the highlighter had;
[github_dark](spatialcoding://construct?path=src%2Fhighlight%2Fpalette.rs%3A%3Agithub_dark)
is decision-40's table, with the text color measured on the reference capture.

- `src/highlight/palette.rs::TokenClass`
- `src/highlight/palette.rs::Paint`
- `src/highlight/palette.rs::SyntaxPalette`
- `src/highlight/palette.rs::impl SyntaxPalette::color()`
- `src/highlight/palette.rs::impl SyntaxPalette::class_color()`
- `src/highlight/palette.rs::etchpad()`
- `src/highlight/palette.rs::github_dark()`

## The highlighters emit classes

The tree-sitter highlighter gives every span its class, and a `constant`
capture has a class of its own because GitHub Dark colors it apart from a type.
The syntect fallback keeps its theme's color as a fixed one. The cache is keyed
by path as before and counts the files it highlighted, which is how a test sees
that a change of mode highlights nothing.

- `src/highlight/treesitter_hl.rs::impl Class::of_capture()`
- `src/highlight/treesitter_hl.rs::impl TreeSitterHighlighter::highlight()`
- `src/highlight/treesitter_hl.rs::into_lines()`
- `src/highlight/syntect_hl.rs::Highlighter`
- `src/highlight/syntect_hl.rs::impl Highlighter::highlight_file()`
- `src/highlight/syntect_hl.rs::impl Highlighter::highlighted_files()`

## The look names the palette and the font

[CanvasLook](spatialcoding://construct?path=src%2Fcanvas%2Flook.rs%3A%3ACanvasLook)
gains `syntax` and `code_family`. Classic asks for GitHub Dark and for the
family `classic-code`, which
[install](spatialcoding://construct?path=src%2Fui%2Ficons.rs%3A%3Ainstall)
registers as egui's own monospace list before JetBrains Mono is put first in
`Monospace`. No font file is added.

- `src/canvas/look.rs::CanvasLook`
- `src/canvas/look.rs::impl CanvasLook::levels()`
- `src/canvas/look.rs::impl CanvasLook::classic()`
- `src/ui/icons.rs::install()`

## The painters

Every painter of code gets its font from
[code_font](spatialcoding://construct?path=src%2Fapp.rs%3A%3Acode_font) or
[line_number_font](spatialcoding://construct?path=src%2Fapp.rs%3A%3Aline_number_font)
and its colors from `look.syntax`. The functions that measure a glyph take the
look too, so an edge end, a name rectangle and the hover stay on the text in
both modes: the two fonts advance 0.600 and 0.602 em. The trace tray asks for
the Etchpad palette whatever the mode.

- `src/app.rs::code_font()`
- `src/app.rs::line_number_font()`
- `src/app.rs::draw_code_text()`
- `src/app.rs::draw_line_numbers()`
- `src/app.rs::paint_projected_code()`
- `src/app.rs::draw_code_bars()`
- `src/app.rs::name_x_range()`
- `src/app.rs::impl SpatialCodingApp::symbol_at()`
- `src/app.rs::impl SpatialCodingApp::draw_edges()`
- `src/app.rs::impl SpatialCodingApp::highlighted_files()`
- `src/ui/trace_tray/card.rs::line_job()`

## Tests

`classic_code_is_github_dark_in_the_classic_code_font` reads the painted
tokens at Classic and at Code and checks that no file was highlighted again;
`the_trace_tray_keeps_its_palette_in_classic` reads the tray's keywords at
Classic. `painted_token_rect`, which the edge-on-glyph tests use, accepts both
code families.

- `tests/e2e/canvas.rs::classic_code_is_github_dark_in_the_classic_code_font()`
- `tests/e2e/canvas.rs::is_code_family()`
- `tests/e2e/canvas.rs::painted_token()`
- `tests/e2e/canvas.rs::painted_token_rect()`
- `tests/e2e/trace_tray.rs::the_trace_tray_keeps_its_palette_in_classic()`
