# File and folder names lose their Min Size sliders

File nodes › File Names and Folders › Folder Names each had a Min Size
slider that few would touch: the file name already fits its node, and a
Classic folder name was never hidden by it. Both are gone, and the canvas
keeps drawing names as it did with their defaults (TASK-141, decision-198).

## The panels

Each section keeps only its switch. In
[draw_files_panel](spatialcoding://construct?path=src%2Fui%2Ffiles_panel.rs%3A%3Adraw_files_panel&excerpt=File%20Names)
and
[draw_folders_panel](spatialcoding://construct?path=src%2Fui%2Ffolders_panel.rs%3A%3Adraw_folders_panel&excerpt=show_folder_names)
the slider rows were removed.

- `src/ui/files_panel.rs::draw_files_panel()`
- `src/ui/folders_panel.rs::draw_folders_panel()`

## The settings

`min_size_pct` left `FilesSettings` and `FoldersSettings`. Both structs are
`#[serde(default)]` and serde skips unknown keys, so a settings file that
still stores the values loads; a new test in the settings store reads one.

- `src/state.rs::FilesSettings`
- `src/state.rs::FoldersSettings`
- `src/settings_store.rs::tests::a_file_with_the_removed_name_min_sizes_still_loads()`

## The sizes, now constants

A file name narrower than its node allows is skipped under
[FILE_NAME_MIN_PX](spatialcoding://construct?path=src%2Fapp.rs%3A%3AFILE_NAME_MIN_PX)
(5 px, the old 50%). A Classic folder name follows the zoom between
[FOLDER_LABEL_MIN_PX](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3AFOLDER_LABEL_MIN_PX)
(13.6 px, the old 60%) and 16 px, so
[folder_label_px](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afolder_label_px)
takes only the zoom.

- `src/app.rs::FILE_NAME_MIN_PX`
- `src/app.rs::impl SpatialCodingApp::draw_file_nodes()`
- `src/app.rs::impl SpatialCodingApp::draw_folder_nodes()`
- `src/canvas/classic.rs::FOLDER_LABEL_MIN_PX`
- `src/canvas/classic.rs::folder_label_px()`

## Tests

The unit test checks the fixed floor at every zoom, and the e2e test reads
the drawn folder name at the smallest zoom: 13.6 px.

- `src/canvas/classic.rs::tests::a_folder_name_follows_the_zoom_between_a_floor_and_sixteen_pixels()`
- `tests/e2e/folders_panel.rs::classic_folder_names_stay_readable_at_minimum_zoom()`
