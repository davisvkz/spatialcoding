# A log capture no longer misses its own events under parallel tests

`opening_files_is_a_span_that_says_how_many_were_opened` sometimes failed with
an empty log, about 3 times in 25 runs once more tests opened files in
parallel. The cause was not in the code under test. It was in how tracing
caches whether anyone wants a log point (TASK-160, decision-216).

## The race, reproduced

tracing records, the first time any thread reaches a log point, whether any
subscriber wants it. While only one subscriber is registered, tracing-core
answers from the reaching thread's own subscriber. Suppose a test thread with
no subscriber reaches a point first, while another test's capture is running.
"Never" gets cached for that point, and the capture misses its own event. The
new test forces exactly that interleaving with two channels. It failed 3 of 3
runs before the fix.

- `src/telemetry.rs::tests::a_capture_sees_a_log_point_another_thread_reaches_first_while_it_runs()`
- `src/telemetry.rs::tests::first_reached_here()`

## The fix

[capture](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Acapture)
now keeps a `NoSubscriber` registered for the whole run, before it installs
its own subscriber. With two subscribers registered, tracing asks all of
them, the running capture included. The silent one wants nothing, so log
points that no capture is recording stay disabled. Check that the doc comment
explains enough for someone upgrading tracing. After the fix, the workspace
tests passed 50 runs in a row.

- `src/telemetry.rs::capture()`
