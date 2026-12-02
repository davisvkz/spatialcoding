# The Classic minimap keeps its proportions and shows folders

The minimap stretched the canvas over its card, each axis at its own scale,
and drew only file blocks; its click was mapped back by a separate function.
At Classic it now keeps the proportions of the canvas, centers the content
and outlines folder frames, as the reference does, and one transform both
draws the map and reads a click (TASK-138.6, decision-193).

## One transform

[MapTransform](spatialcoding://construct?path=src%2Fcanvas%2Fminimap.rs%3A%3AMapTransform)
holds the world extent, the origin and the scale.
[uniform](spatialcoding://construct?path=src%2Fcanvas%2Fminimap.rs%3A%3AMapTransform%3A%3Auniform)
is Classic and
[stretched](spatialcoding://construct?path=src%2Fcanvas%2Fminimap.rs%3A%3AMapTransform%3A%3Astretched)
the levels.

- `src/canvas/minimap.rs::MapTransform`
- `src/canvas/minimap.rs::impl MapTransform::uniform()`
- `src/canvas/minimap.rs::impl MapTransform::stretched()`
- `src/canvas/minimap.rs::impl MapTransform::to_map()`
- `src/canvas/minimap.rs::impl MapTransform::to_world()`

## A style per mode

[MinimapStyle](spatialcoding://construct?path=src%2Fcanvas%2Fminimap.rs%3A%3AMinimapStyle)
is part of the canvas look. The Classic colors are white at an opacity as a
browser composites it:
[css_rgba](spatialcoding://construct?path=src%2Fcanvas%2Flook.rs%3A%3Acss_rgba)
exists because egui premultiplies in linear space and the same numbers came
out several times brighter.

- `src/canvas/minimap.rs::MinimapStyle`
- `src/canvas/minimap.rs::impl MinimapStyle::classic()`
- `src/canvas/minimap.rs::impl MinimapStyle::levels()`
- `src/canvas/look.rs::css_rgba()`
- `src/canvas/look.rs::CanvasLook`

## Drawing and the folder frames

[draw](spatialcoding://construct?path=src%2Fcanvas%2Fminimap.rs%3A%3AMinimap%3A%3Adraw&excerpt=style.frame)
paints the frames under the files. The card's size is the style's until the
user drags the corner.
[minimap_folder_frames](spatialcoding://construct?path=src%2Fapp.rs%3A%3ASpatialCodingApp%3A%3Aminimap_folder_frames)
lists the folders the canvas shows as frames.

- `src/canvas/minimap.rs::impl Minimap::draw()`
- `src/canvas/minimap.rs::impl Minimap::transform()`
- `src/canvas/minimap.rs::impl Minimap::card_rect()`
- `src/app.rs::impl SpatialCodingApp::minimap_folder_frames()`
- `src/app.rs::impl SpatialCodingApp::minimap_geometry()`

## Tests

- `src/canvas/minimap.rs::tests::content_keeps_its_aspect_ratio_and_is_centered()`
- `src/canvas/minimap.rs::tests::a_click_maps_back_through_the_same_transform()`
- `tests/e2e/shell.rs::the_classic_minimap_keeps_the_aspect_ratio_is_centered_and_shows_folder_frames()`
- `tests/e2e/shell.rs::a_click_on_the_minimap_goes_to_the_world_point_drawn_there()`
- `tests/e2e/shell.rs::the_levels_minimap_is_stretched_over_its_card_without_folder_frames()`
