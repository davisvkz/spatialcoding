# The per-frame poll as ordered, named steps

`poll_lsp` runs every frame and handled eight unrelated kinds of background
work in one function. The order of those steps matters, but nothing in the
code said so. This round first pins the order facts no test covered. It then
splits the poll into named steps in its own module, `src/workspace/poll.rs`,
keeping the same order (TASK-158). Behavior does not change.

## The order pins

Read these first. They passed before the refactor and pass unchanged after
it. Five deliberate breaks each failed one of them, including publishing the
indexer's news before the comparison is polled.

[comparison_asked](spatialcoding://construct?path=src%2Fworkspace%2Ftests.rs%3A%3Acomparison_asked)
works without a Git repository: in a folder that is not a repository, the
comparison answers Unavailable from its worker. The publication test counts
publications by the edge store's revision, not through
`telemetry::capture`, which sometimes misses events when tests run in
parallel (TASK-160).

- `src/workspace/tests.rs::poll_until()`
- `src/workspace/tests.rs::comparison_asked()`
- `src/workspace/tests.rs::a_comparison_answer_for_the_texts_it_was_asked_about_is_kept()`
- `src/workspace/tests.rs::a_comparison_answer_for_texts_changed_since_it_was_asked_is_dropped()`
- `src/workspace/tests.rs::a_poll_publishes_the_edges_once_when_the_indexer_and_the_comparison_both_have_news()`
- `src/workspace/tests.rs::an_open_diff_is_asked_again_in_the_poll_where_the_git_status_arrives()`

## The steps

[poll_lsp](spatialcoding://construct?path=src%2Fworkspace%2Fpoll.rs%3A%3Apoll_lsp)
now calls the steps in the old order and ends with one publication. Its doc
comment says which orders matter and why. Each step's body is the old code,
checked line by line. `auto_open_matches` moved here unchanged. `edges.rs`
keeps the edge rebuild and publishing.

- `src/workspace/poll.rs::poll_lsp()`
- `src/workspace/poll.rs::follow_lsp_settings()`
- `src/workspace/poll.rs::finish_installs()`
- `src/workspace/poll.rs::hand_out_answers()`
- `src/workspace/poll.rs::auto_open_matches()`
- `src/workspace/poll.rs::follow_working_tree()`
- `src/workspace/poll.rs::take_comparison()`
- `src/workspace/edges.rs::apply_dependency_edges()`
- `src/workspace.rs`
