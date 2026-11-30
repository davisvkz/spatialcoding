# Ports for the nodes in view, and folders drawn without recounting their depth

The last round measured the ports and the folders and left them. Timing inside them showed neither was what it seemed: the ports were collected for every edge of the canvas though only a node in view draws them, and most of the folders' time went to sorting them by a depth read from the path at every comparison. Ports go from 0.36 to 0.07 ms and folders from 0.52 to 0.12 ms; a still frame at the text level from 2.3 to 1.4 ms.

## Ports only for what is in view

The canvas names the nodes in view and [collect_visible_ports](spatialcoding://construct?path=src%2Fedges%2Fports.rs%3A%3Acollect_visible_ports) skips every edge that touches none of them. The ends are sorted and the ones that share a port folded, instead of a map keyed by node, line and side.

- `src/edges/ports.rs::collect_visible_ports()`
- `src/edges/ports.rs::collect_ports()`
- `src/app.rs::impl SpatialCodingApp::collect_ports()`

## A folder's depth is read once

The folders are sorted outermost first, and deeper ones fade with the zoom. Both read the depth from the path; it is now read once for each folder a frame.

- `src/app.rs::impl SpatialCodingApp::draw_folder_nodes()`

## The folder distance of an edge copies nothing

Every edge drawn asks how many folders apart its ends are, for its opacity. The components of the two paths are compared in place.

- `src/edges/geometry.rs::folder_distance()`

## Tests

- `src/edges/ports.rs::mod tests::the_ports_of_the_nodes_asked_for_are_the_ones_they_have_among_all()`
- `src/edges/geometry.rs::mod tests::folder_distance_counts_steps_through_the_closest_shared_folder()`
