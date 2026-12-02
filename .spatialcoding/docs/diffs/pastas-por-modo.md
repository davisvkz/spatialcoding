# Folders are shown by default, drawn as v2 does at Classic and as the Etchpad does at the levels

Hide Folders was on by default although every capture of both references
shows the frames. At Classic a folder had become the khaki directory box of
the levels, with a name that vanished far zoomed out; at the levels the name
sat above the box and Architecture lost the directories inside a folder
(TASK-138.3 with decision-189, TASK-139.6 with decision-190).

## The default

`hide_folders` is `false` in
[FoldersSettings::default](spatialcoding://construct?path=src%2Fstate.rs%3A%3AFoldersSettings%3A%3Adefault).
There is no migration: a settings file that stores the field keeps it.

- `src/state.rs::impl Default for FoldersSettings::default()`
- `src/settings_store.rs::tests::folder_frames_show_by_default_and_a_stored_choice_is_kept()`

## Classic: frame, name and collapsed card

A new module holds what Classic draws its own way.
[folder_frame](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afolder_frame)
is an unfilled grey outline one pixel wide at every depth.
[folder_label_px](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afolder_label_px)
keeps the name between a floor of 10 to 16 px, which Min Size chooses, and
16 px, so the name is never hidden (decision-91, recorded long ago and never
implemented).
[folder_card](spatialcoding://construct?path=src%2Fcanvas%2Fclassic.rs%3A%3Afolder_card)
is the neutral collapsed card from before the theme change.

- `src/canvas/classic.rs::folder_frame()`
- `src/canvas/classic.rs::folder_label_px()`
- `src/canvas/classic.rs::folder_card()`
- `src/canvas/classic.rs::FolderCard`
- `src/canvas/classic.rs::card_border()`

## The levels: a title inside the box

[paint_directory_box](spatialcoding://construct?path=src%2Fapp.rs%3A%3Apaint_directory_box)
fills a directory with the well of its recipe.
[directory_band](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Adirectory_band)
is the strip inside its top and
[paint_directory_header](spatialcoding://construct?path=src%2Fcanvas%2Fcard_style.rs%3A%3Apaint_directory_header)
writes the folder icon, `name/` and `directory` in it. Titles are collected
as `DirectoryTitle`s and painted after every box; one that would cover an
earlier one joins it as `crates/ › ignore/`
([directory_path](spatialcoding://construct?path=src%2Fapp.rs%3A%3Adirectory_path)
writes pass-through folders the same way).

- `src/app.rs::impl SpatialCodingApp::draw_folder_nodes()`
- `src/app.rs::paint_directory_box()`
- `src/app.rs::DirectoryTitle`
- `src/app.rs::directory_path()`
- `src/app.rs::merged_parts()`
- `src/canvas/card_style.rs::directory_band()`
- `src/canvas/card_style.rs::paint_directory_header()`

## Collapsed folders and Architecture

[draw_folder_card](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Adraw_folder_card)
calls the Classic card or, at a level, draws the same directory box with the
file count in its title. At Architecture it also draws the directories
inside the card at their own bounds, and
[architecture_ghosts](spatialcoding://construct?path=src%2Fcanvas%2Fghosts.rs%3A%3Aarchitecture_ghosts)
gives every file a ghost of one height at the top of the file.

- `src/app.rs::impl SpatialCodingApp::draw_folder_card()`
- `src/canvas/ghosts.rs::architecture_ghosts()`
- `src/canvas/ghosts.rs::FILE_GHOST_HEIGHT`

## Tests

- `tests/e2e/folders_panel.rs::folder_frames_show_by_default_and_names_follow_the_display_switches()`
- `tests/e2e/folders_panel.rs::classic_folder_frames_are_unfilled_one_pixel_outlines_at_every_depth()`
- `tests/e2e/folders_panel.rs::classic_folder_names_stay_readable_at_minimum_zoom()`
- `tests/e2e/folders_panel.rs::a_collapsed_folder_at_classic_is_a_neutral_card()`
- `tests/e2e/canvas.rs::a_directory_has_its_name_and_kind_inside_its_box_at_the_levels()`
- `tests/e2e/canvas.rs::architecture_shows_nested_directories_and_uniform_file_ghosts()`
