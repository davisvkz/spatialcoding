# The log names the build commit and the opened project's commit

A log said which version ran (always 0.1.0) but not which code, nor which tree
the opened project was on. Now each run can be tied to both commits (TASK-137).

## The build commit

A new build script asks Git for the short hash of `HEAD` and whether tracked
files differ from it, and passes it to the compiler as `SPATIALCODING_COMMIT`.
It reruns only when `HEAD`, the branch ref, the index or `src/` change. The
start line of [init](spatialcoding://construct?path=src%2Ftelemetry.rs%3A%3Ainit&excerpt=SPATIALCODING_COMMIT)
logs it.

- `build.rs::main()`
- `src/telemetry.rs::init()`

## The opened project's commit

Opening a folder spawns a thread that logs its branch and HEAD with
[log_project_commit](spatialcoding://construct?path=src%2Fapp.rs%3A%3Alog_project_commit),
so the three `git` calls stay off the UI thread.

- `src/app.rs::impl SpatialCodingApp::open_folder()`
- `src/app.rs::log_project_commit()`
- `src/git/repo.rs::impl GitRepo::head_commit()`
