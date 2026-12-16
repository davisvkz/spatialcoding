# The trace tray costs nothing on a still frame

With the tray open every frame worked the callers, the members and the call sites out again, by scanning every relation, and every answer of a language server started a new reading of the closed files. This round measures that, then keeps what does not change: the open tray now costs what a frame without it costs, and an indexing server starts 12 readings where it started 144.

## Measuring first

The readings started and the times the tray's lists are worked out are counted, so a test asserts a number and not a time. Two ignored perf cases print the times of the reading and the frames while a server indexes.

- `src/trace/reach.rs::Reach`
- `src/trace/view.rs::TraceView`
- `tests/e2e/perf.rs::trace_reach_with_one_file_open()`
- `tests/e2e/perf.rs::trace_tray_while_indexing_fake_lsp()`

## Who uses a construct is read, not searched for

[inbound](spatialcoding://construct?path=src%2Fanalysis%2Frelations.rs%3A%3ARelationIndex%3A%3Ainbound) and `outbound` read a list filed under the construct and everything that holds it. The lists are filed on the first question, because the canvas builds the index often and never asks. Climbing the parents works on the text of the keys and allocates nothing; a construct is found by its key in a map.

- `src/analysis/relations.rs::Ends`
- `src/analysis/relations.rs::impl RelationIndex::index_ends()`
- `src/analysis/relations.rs::impl RelationIndex::inbound()`
- `src/analysis/relations.rs::impl RelationIndex::outbound()`
- `src/analysis/relations.rs::impl RelationIndex::between()`
- `src/analysis/relations.rs::impl RelationIndex::parent_str()`
- `src/analysis/relations.rs::impl RelationIndex::is_within()`
- `src/model/cache.rs::impl FileConstructs::get()`
- `src/model/key.rs::ConstructKey`
- `src/trace/mod.rs::impl Scene<'a>::is_within()`
- `src/trace/mod.rs::touched_of()`
- `src/trace/mod.rs::visible_members()`
- `src/trace/mod.rs::call_sites()`

## The tray's answers are kept

[refresh](spatialcoding://construct?path=src%2Ftrace%2Fview.rs%3A%3Arefresh) works the lists out when the relations, the constructs, the reading, or the tray's frame and options changed, once a frame. The tray draws from them and the canvas takes its marks from the same answers; a reader that comes after a change in the middle of a frame gets them worked out on the spot.

- `src/trace/view.rs::Worked`
- `src/trace/view.rs::Key`
- `src/trace/view.rs::refresh()`
- `src/trace/view.rs::worked()`
- `src/trace/view.rs::scene()`
- `src/trace/view.rs::work_out()`
- `src/trace/actions.rs::on_canvas()`
- `src/trace/actions.rs::canvas_of()`
- `src/trace/mod.rs::impl Scene<'a>::of()`
- `src/trace/mod.rs::impl Scene<'a>::with_nodes()`
- `src/model/cache.rs::impl ConstructCache::revision()`
- `src/ui/trace_tray/mod.rs::body()`
- `src/ui/trace_tray/mod.rs::groups()`
- `src/ui/trace_tray/column.rs::primary_column()`

## The closed files are read again only for what changed

The indexer counts an answer only when it changes what is known of a symbol's uses, and while it still waits for answers a reading is started at most every quarter of a second. The watcher's batch names the files to read again; the rest keep their text and constructs. The folder's list is told apart by a hash, and the text of an open file is copied for the thread once per content.

- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::receive()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::set_reach()`
- `src/analysis/dependencies/indexer.rs::impl DependencyIndexer::answers()`
- `src/trace/reach.rs::DiskChange`
- `src/trace/reach.rs::impl Reach::disk_changed_at()`
- `src/trace/reach.rs::folder_of()`
- `src/trace/reach.rs::input_of()`
- `src/trace/reach.rs::read()`
- `src/trace/reach.rs::refresh()`
- `src/app.rs::impl SpatialCodingApp::follow_disk()`

## Tests

- `src/analysis/relations.rs::mod tests::who_uses_a_construct_is_read_from_the_index_as_a_scan_would_find_it()`
- `src/trace/reach.rs::mod tests::a_change_on_disk_reads_again_the_files_it_names_and_keeps_the_rest()`
- `src/trace/reach.rs::mod tests::the_text_of_an_open_file_is_copied_for_a_reading_only_when_it_is_another()`
- `tests/e2e/trace_tray.rs::a_still_frame_works_nothing_out_and_each_change_is_seen_on_the_next_one()`
- `tests/e2e/trace_tray.rs::the_answers_of_a_server_that_is_indexing_start_few_readings()`
