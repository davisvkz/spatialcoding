# Cards, wires and the trace redesigned, and the backlog closed

This round redrew the canvas after the Etchpad and CodeCanvas references (blocks with titles, merged wires, the trace on the map) and then closed every open Backlog task, from small fixes to the structural diff. Read it in this order: what you see first, then what the analysis learned, then the three new features.

## Cards, wires and the trace

A construct is a card with a title at every semantic level, wires between the same two ends are merged and fanned, and the trace tray marks its cards on the canvas. Start at [paint_header](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Apaint_header).

- `src/canvas/card_style.rs::paint_header()`
- `src/canvas/card_style.rs::paint_veil()`
- `src/edges/renderer.rs::merge_wires()`
- `src/edges/renderer.rs::fan_out()`
- `src/edges/renderer.rs::paint_wires()`
- `src/trace/actions.rs::on_canvas()`

## Small fixes

Collapse long files acts on the files already open, the commit list follows the repository, and the language server's hover is shown under a pinned symbol.

- `src/workspace.rs::apply_long_file_setting()`
- `src/analysis/lsp/client.rs::impl LspClient::provides_hover()`
- `src/ui/lsp_panel.rs::draw_lsp_panel()`

## What the analysis reads now

Crate roots from Cargo.toml, Go packages of several files, bare JS/TS imports under a source root, a role table per language for the syntax tree (with Java), and a taxonomy for the languages besides Rust.

- `src/analysis/dependencies/local/cargo_manifest.rs::named_roots()`
- `src/analysis/dependencies/local.rs::go_package_targets()`
- `src/analysis/dependencies/local.rs::guess_source_root()`
- `src/analysis/cst_style.rs::roles()`
- `src/analysis/cst_style.rs::default_visible()`
- `src/analysis/taxonomy.rs::table()`
- `src/analysis/taxonomy.rs::access()`
- `src/model/groups.rs::type_groups()`
- `src/workspace.rs::unpin_selected()`

## GitHub repositories without a clone

A public repository is read through the API: its tree first, a file when it is opened. Only a fake server was used to verify it.

- `src/server/github.rs::impl RepoRef::parse()`
- `src/server/github.rs::fetch_tree()`
- `src/ui/github_dialog.rs::poll()`
- `src/ui/github_dialog.rs::draw()`

## AI overlays

Markdown documents of the project with links to constructs, a reader, and a hull around the constructs of a section. The link is resolved by [resolve](spatialcoding://construct?path=src%2Foverlays.rs%3A%3ALinkIndex%3A%3Aresolve).

- `src/overlays.rs::scan()`
- `src/overlays.rs::impl LinkIndex::resolve()`
- `src/overlays.rs::impl Document::parse()`
- `src/overlays.rs::hull()`
- `src/ui/overlays_panel.rs::follow()`
- `src/ui/overlays_panel.rs::draw_overlays_panel()`

## Structural diff

Which scopes changed, by construct key. The rule for what is listed (leaves only) is in [compare_texts](spatialcoding://construct?path=src%2Fgit%2Fstructural.rs%3A%3Acompare_texts); isolating hides files and veils cards without moving anything.

- `src/git/structural.rs::compare_texts()`
- `src/git/structural.rs::compare()`
- `src/git/structural.rs::story_traces()`
- `src/ui/structure_panel.rs::sync()`
- `src/ui/structure_panel.rs::draw()`
- `src/ui/structure_panel.rs::marks()`
- `src/ui/structure_panel.rs::isolated_files()`
- `src/canvas/card_style.rs::paint_diff_dot()`
