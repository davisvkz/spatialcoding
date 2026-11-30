# The trace tray reads the whole project

The tray only knew the files open on the canvas, so a caller in a closed file was missing. This round makes it read past them, adds the callout on the call site, settles what the prototype's chapter 05 left open (members, trail limits, keys) and reproduces the recordings on ripgrep with the real rust-analyzer.

## Reading past the open files

With the tray open, [refresh](spatialcoding://construct?path=src%2Ftrace%2Freach.rs%3A%3Arefresh) takes a picture of what is open and [read](spatialcoding://construct?path=src%2Ftrace%2Freach.rs%3A%3Aread) runs in a thread: imports from the syntax of every file, the uses the indexer already had in closed files, and the files to hand to the language servers. The result is a second relation index; the canvas never reads it.

- `src/trace/reach.rs::read()`
- `src/trace/reach.rs::refresh()`
- `src/trace/reach.rs::closed_id()`
- `src/trace/reach.rs::Reading`
- `src/trace/reach.rs::impl Reach::is_loading()`
- `src/edges/edge_store.rs::impl EdgeStore::add_link()`

## What the indexer keeps for closed files

The indexer already had the references of closed files and dropped them when it made links. It now hands them over, reads files that have no node, and counts its answers so a reading knows when it is behind.

- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::set_reach()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::uses_beyond_open()`
- `src/analysis/dependencies/indexer.rs::links_beyond()`
- `src/analysis/dependencies/mod.rs::usage_occurrences_up_to()`

## Asking where the names are defined

A dependency with no import (a path, a method, another module) is found by asking the server where each name of the traced construct is defined. A server that is still indexing is asked again once it is ready.

- `src/trace/reach.rs::names_in()`
- `src/trace/reach.rs::discover()`
- `src/trace/reach.rs::impl Reach::receive()`
- `src/analysis/lsp/client.rs::impl LspClient::definition_files()`
- `src/analysis/lsp/manager.rs::LspRequest`

## The scene and the actions

The scene reads both indexes and leaves out a relation of the second whose two files are open now. Members are every construct inside the traced one, and a use touches the innermost. Going to a closed construct opens its file; stepping through call sites opens nothing.

- `src/trace/mod.rs::impl Scene<'a>::with_reading()`
- `src/trace/mod.rs::impl Scene<'a>::links()`
- `src/trace/mod.rs::impl Scene<'a>::is_closed()`
- `src/trace/mod.rs::members()`
- `src/trace/mod.rs::touched()`
- `src/trace/actions.rs::go_to()`
- `src/trace/actions.rs::call_site()`
- `src/trace/actions.rs::open_on_canvas()`

## The tray: closed rows and notices

A closed row has a chip and an "Open on the canvas" link; the column says where it read and what may be missing.

- `src/ui/trace_tray/column.rs::source_of()`
- `src/ui/trace_tray/column.rs::imports_only()`
- `src/ui/trace_tray/column.rs::where_read()`
- `src/ui/trace_tray/column.rs::item_row()`

## The callout

A box over the exact name at the call site, in three looks, with a beam to the edge of its line, in the card and on the canvas.

- `src/ui/tokens.rs::Callout`
- `src/ui/trace_tray/card.rs::draw()`
- `src/ui/trace_tray/ribbon.rs::beam()`
- `src/ui/trace_tray/ribbon.rs::paint()`
- `src/trace/actions.rs::on_canvas()`

## Trail limits, story traces, keys, the bar and the columns

- `src/trace/mod.rs::impl TraceState::explore_trail()`
- `src/trace/mod.rs::impl TraceState::step_into()`
- `src/trace/actions.rs::open_trail()`
- `src/trace/actions.rs::give_keys()`
- `src/trace/actions.rs::resize()`
- `src/ui/trace_tray/mod.rs::header()`
- `src/ui/trace_tray/column.rs::divider()`
- `src/commands/registry.rs::trace_commands()`

## Enum variants and what a call site is

A variant is a symbol the indexer asks about, so a use of `Enum::Variant` touches the variant. The names of one path are one call site and an import counts only when it is the caller's only place: on ripgrep `run` now reads 4 of 46 and 1/4, as recorded.

- `src/analysis/lsp/mod.rs::SymbolKind`
- `src/analysis/dependencies/mod.rs::pick_symbols()`
- `src/trace/mod.rs::call_sites()`
- `src/trace/mod.rs::impl Scene<'a>::with_texts()`

## Tests

The e2e harness reads the closed files on the frame so every run sees the same thing; the ripgrep test is ignored and needs the fixture and rust-analyzer.

- `tests/e2e/trace_tray.rs::a_caller_in_a_closed_file_is_listed_read_and_followed_without_opening_it()`
- `tests/e2e/trace_tray.rs::the_replays_on_ripgrep_with_only_the_starting_file_open()`
- `tests/e2e/common.rs::app_sized()`
