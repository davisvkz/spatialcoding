# The log speaks while a frame hangs, and says which machine and how much memory

The per-run log could only say a frame was slow after it ended, so a hang left it silent. It did not say which GPU, driver or session the run had, nothing measured memory, and an early `process::exit` could drop the last lines, which are usually the error that explains the exit. Now a watchdog thread reports a frame that is still open, naming the part that is running. A GUI run logs its machine, the summary every minute carries memory, and an early exit flushes the file first (TASK-131, doc-3 "Logs").

## A frame that does not end

The probe now also keeps the innermost part running ([open_part](spatialcoding://construct?path=src%2Fprobe.rs%3A%3Aopen_part)), and only does so while frames are watched. [FrameWatch](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3AFrameWatch) stamps the start of each frame into atomics. The `frame-watchdog` thread reads them every 250 ms and asks [StuckWatch](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3AStuckWatch) whether a report is due: at 3 s, then every 10 s, as an error from 30 s. When a reported frame ends, `frame unstuck` gives its total time.

- `src/probe.rs::open_part()`
- `src/probe.rs::scope()`
- `src/probe.rs::impl Drop for Scope::drop()`
- `src/telemetry.rs::impl StuckWatch::check()`
- `src/telemetry.rs::spawn_watchdog()`
- `src/telemetry.rs::impl FrameWatch::enable()`
- `src/telemetry.rs::impl FrameWatch::begin()`
- `src/telemetry.rs::impl FrameWatch::record()`

## Machine and memory

[log_environment](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Alog_environment) runs when the window is created and reads the OpenGL strings from eframe's glow context. [memory](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Amemory) reads `VmRSS` and `VmHWM` from `/proc/self/status`. The `frame times` summary now carries memory and the size of the canvas.

- `src/telemetry.rs::log_environment()`
- `src/telemetry.rs::memory()`
- `src/telemetry.rs::parse_status()`
- `src/main.rs::main()`

## Exiting without losing lines

[Guard::exit](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3AGuard%3A%3Aexit) drops the writer's guard, which flushes its queue, and then exits. `main` and `run_mcp` use it for every exit after `init`.

- `src/telemetry.rs::impl Guard::exit()`
- `src/main.rs::run_mcp()`
