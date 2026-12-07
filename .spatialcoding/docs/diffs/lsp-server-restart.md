# Start a language server that dies again, and give tsserver room

On a ~2,650-file TypeScript monorepo, tsserver ran out of V8 heap (Node's
~4 GB default) while answering references, and aborted with SIGABRT. The
LSP manager's worker kept the dead client. Each of ~15,500 queued indexer
requests then failed after a 50 ms wait, for 20 minutes, filling a 29 MB log,
and the dependency edges stopped growing. The server still read Ready, and
only a manual restart helped (TASK-145, decision-205, decision-206). The
crash was reproduced outside the app, and a run with the new heap went past
it.

## Restart in the worker

After each request the worker asks
[is_closed](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fclient.rs%3A%3ALspClient%3A%3Ais_closed).
When the server exited, the worker warns once and marks the server Starting
*before* it answers the failed request. That order is what makes the
dependency indexer ask that file again once the new server is ready.
[restart](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fmanager.rs%3A%3Arestart)
then tries again after 1 s, 5 s and 15 s. After the last try the server
reads Failed, and the worker answers every later request at once, without
touching the client or logging a line per request. The worker also logs
through its creator's tracing dispatcher, so tests can capture its lines.

- `src/analysis/lsp/manager.rs::RESTART_DELAYS`
- `src/analysis/lsp/manager.rs::start_worker()`
- `src/analysis/lsp/manager.rs::restart()`
- `src/analysis/lsp/client.rs::impl LspClient::is_closed()`
- `src/analysis/lsp/client.rs::impl LspClient::request_timeout()`

`request_timeout` now logs "language server closed" at debug, so an exit
is one warning (the manager's), not two.

## More heap for tsserver

[settings](spatialcoding://construct?path=src%2Fanalysis%2Flsp%2Fmod.rs%3A%3AServerId%3A%3Asettings)
now sends `maxTsServerMemory` to typescript-language-server, which passes it
to tsserver as `--max-old-space-size`. It is a ceiling, not a reservation.

- `src/analysis/lsp/mod.rs::TSSERVER_MEMORY_MB`
- `src/analysis/lsp/mod.rs::impl ServerId::settings()`

## Tests

`exiting_launcher` is an in-process server that drops its pipes on a chosen
request. The tests check four things:

- The next request is answered by a new server, with one warning.
- The failed answer arrives while the server reads Starting. The second start is held on a channel, so this is not timed.
- After the last restart the server is Failed and 100 requests fail in under a second.
- A manual restart starts it again.

An ignored test SIGKILLs the real typescript-language-server mid-session.

- `src/analysis/lsp/manager.rs::tests::exiting_launcher()`
- `src/analysis/lsp/manager.rs::tests::a_server_that_exits_is_started_again()`
- `src/analysis/lsp/manager.rs::tests::the_server_reads_starting_while_it_is_started_again()`
- `src/analysis/lsp/manager.rs::tests::a_server_that_keeps_exiting_fails_fast_after_the_last_restart()`
- `src/analysis/lsp/manager.rs::tests::real_typescript_server_killed_mid_session_is_started_again()`
- `src/analysis/lsp/mod.rs::tests::tsserver_gets_more_heap_than_the_node_default()`
