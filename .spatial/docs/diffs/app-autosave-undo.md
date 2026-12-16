# Autosave and the undo snapshot leave SpatialCodingApp

TASK-150 split `src/app.rs` into files, but each file is one more
`impl SpatialCodingApp`, so every method still reaches all 19 fields. This
round moves out two jobs that do not belong to the shell. The first is
writing the settings and pins: four fields only `src/app.rs` used, and the
same throttle written twice. The second is the frame's undo snapshot. Both
moved jobs take `&mut AppState` and hold no reference to the app. Behavior
does not change (TASK-161, decision-217).

## The pins

Read these first. They pass before the move and unchanged after it. Three
deliberate breaks each failed one of them: removing the settings throttle,
rewriting unchanged settings, and saving the pins only when settings are
kept. The throttle's phase follows the last check, not the change: a change
made right after a write is written on the fourth frame of 0.25 s.

- `tests/e2e/panel_chrome.rs::settings_are_written_at_most_once_a_second_and_only_when_they_changed()`
- `tests/e2e/layout_panel.rs::the_session_follows_the_canvas_even_when_settings_are_not_kept()`

## Autosave

[Autosave](spatialcoding://construct?path=src%2Fapp%2Fautosave.rs%3A%3AAutosave)
owns the settings path, the last saved JSON and the two check times.
[save_if_changed](spatialcoding://construct?path=src%2Fapp%2Fautosave.rs%3A%3AAutosave%3A%3Asave_if_changed)
writes the settings and then the pins, as before. The pins are still
followed when settings are not kept.
[due](spatialcoding://construct?path=src%2Fapp%2Fautosave.rs%3A%3Adue)
replaces the two copies of the throttle. `enable_settings_persistence` stays
public and delegates, so `main.rs` and the tests are unchanged. `on_exit` is
unchanged.

- `src/app/autosave.rs::Autosave`
- `src/app/autosave.rs::impl Autosave::enable()`
- `src/app/autosave.rs::impl Autosave::layouts_dir()`
- `src/app/autosave.rs::impl Autosave::save_if_changed()`
- `src/app/autosave.rs::due()`
- `src/app/autosave.rs::save_pins()`
- `src/app.rs::impl SpatialCodingApp::enable_settings_persistence()`
- `src/app/project.rs::impl SpatialCodingApp::open_folder()`

## The undo snapshot

[watch_canvas](spatialcoding://construct?path=src%2Fundo.rs%3A%3Awatch_canvas)
holds the frame's mark, capture and `mem::take`, next to `undo` and `redo`,
which do the same take-and-put-back.
[update_frame](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Aupdate_frame&excerpt=watch_canvas)
calls it once. The repaint while a change settles stays in the app. The new
unit test failed with `watch_canvas` as a no-op and with `dragging` ignored.

- `src/undo.rs::watch_canvas()`
- `src/undo.rs::tests::watching_the_canvas_each_frame_makes_a_settled_change_a_step()`
- `src/app.rs::impl SpatialCodingApp::update_frame()`

## A stray comment

The doc comment of the `bridge` field had merged into the comment of
`frames`. It is back above `bridge`.

- `src/app.rs::SpatialCodingApp`
