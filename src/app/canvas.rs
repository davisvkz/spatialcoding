//! The canvas of a frame: its input (drop, camera, clicks, drags), the
//! layers painted in order, and what floats over it (tags, hull, minimap,
//! viewport details).

use super::folders::is_pass_through;
use super::level::semantic_area;
use super::SpatialCodingApp;
use crate::canvas::code_text::code_char_width;
use crate::canvas::renderer::CanvasRenderer;
use crate::canvas::semantic::CanvasMode;
use crate::edges::renderer as edge_renderer;
use crate::input;
use crate::nodes::lod::LodLevel;
use crate::state::Tool;
use crate::ui;
use crate::workspace;

impl SpatialCodingApp {
    /// Settings → Viewport Details and Activity Indicator.
    fn draw_canvas_overlays(&self, painter: &egui::Painter, canvas_rect: egui::Rect) {
        let theme = &self.state.theme;
        let font = egui::FontId::monospace(10.5);
        if self.state.settings.show_viewport_details {
            let vp = &self.state.viewport;
            let text = format!("{:.3}x  L{}  {:.0},{:.0}", vp.zoom, LodLevel::from_zoom(vp.zoom).number(), -vp.offset.x, -vp.offset.y);
            let room = self.state.above_tray(canvas_rect, canvas_rect.left(), canvas_rect.left() + 220.0);
            painter.text(
                room.left_bottom() + egui::vec2(12.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                text,
                font.clone(),
                theme.text_muted,
            );
        }
        if self.state.settings.show_activity_indicator {
            let loading = self.state.loaded_dir.as_deref().and_then(|root| self.state.lsp.manager.loading_message(root));
            if loading.is_some() {
                self.repaint.request_repaint_after(std::time::Duration::from_millis(250));
            }
            let busy = if let Some(text) = loading.as_deref() {
                Some(text)
            } else if self.state.deps.is_waiting() {
                Some("Analyzing dependencies with the language servers…")
            } else if self.state.changes.is_loading() {
                Some("Reading Git changes…")
            } else {
                None
            };
            if let Some(text) = busy {
                let middle = canvas_rect.center().x;
                let room = self.state.above_tray(canvas_rect, middle - 200.0, middle + 200.0);
                painter.text(
                    room.center_bottom() + egui::vec2(0.0, -10.0),
                    egui::Align2::CENTER_BOTTOM,
                    text,
                    font,
                    theme.text_secondary,
                );
            }
        }
    }

    /// The canvas of a frame: what was dropped on it, the camera, the layers
    /// from the background up, then the clicks and drags on it.
    pub(super) fn draw_canvas(&mut self, ui: &mut egui::Ui) {
        let previous_mode = self.state.canvas_mode();
        let canvas_rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(canvas_rect, egui::Sense::click_and_drag());
        // Commands under the pointer (F, Shift+E, Ctrl+R…) read these.
        self.state.canvas_rect = canvas_rect;
        self.open_dropped(&response);
        // The trace tray floats over the canvas: under it the pointer is the
        // tray's, so nothing of the canvas is hovered, scrolled or zoomed.
        let under_tray = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| self.state.under_tray(at));
        self.state.hover_screen = ui.input(|i| i.pointer.hover_pos()).filter(|p| canvas_rect.contains(*p) && !under_tray);
        self.apply_pending_camera(canvas_rect);
        self.move_camera(ui, &response, if under_tray { egui::Rect::NOTHING } else { canvas_rect }, previous_mode);

        let painter = ui.painter_at(canvas_rect);
        let part = crate::probe::scope("canvas: background");
        CanvasRenderer::draw_background(
            &painter,
            &self.state.viewport,
            canvas_rect,
            self.state.look(),
            self.state.settings.show_grid,
        );
        drop(part);
        self.prepare_frame(ui, &response, canvas_rect);
        self.paint_layers(ui, &painter, canvas_rect);

        let drilled = self.handle_double_click(ui, &response);
        if response.clicked() && !drilled {
            self.handle_click(ui, &response, &painter);
        }
        self.handle_drag(ui, &response);
    }

    /// A file or folder dragged from the Workspace tree and dropped here.
    fn open_dropped(&mut self, response: &egui::Response) {
        if let Some(drag) = response.dnd_release_payload::<ui::sidebar_left::TreeDrag>() {
            if drag.0.is_dir() {
                workspace::open_folder_on_canvas(&mut self.state, &drag.0);
            } else {
                workspace::open_file(&mut self.state, &drag.0);
            }
        }
    }

    /// What was asked of the camera since the last frame: fit the files in
    /// view, or go to a reference.
    fn apply_pending_camera(&mut self, canvas_rect: egui::Rect) {
        if std::mem::take(&mut self.state.pending_fit)
            && let Some(world_rect) = input::compute_nodes_bounding_rect(&self.state)
        {
            self.state.viewport.fit_to_rect(world_rect, canvas_rect);
        }

        if let Some(world) = self.state.pending_focus.take() {
            // Jump to a reference: readable text (unless Keep Zoom), centered
            // on its line, gliding there with Smooth Transition.
            let mode = self.state.canvas_mode();
            let keep_zoom = self.state.settings.lsp.keep_zoom;
            let smooth_transition = self.state.settings.lsp.smooth_transition;
            if !keep_zoom && (LodLevel::from_zoom(self.state.viewport.zoom) != LodLevel::L1
                || mode != CanvasMode::Code) {
                self.state.viewport.zoom = 1.0;
                self.state.viewport.target_zoom = 1.0;
                // Following a reference is reading code: show the Code level.
                self.state.settings.canvas_mode = CanvasMode::Code;
            }
            let world = self.project_focus(world);
            let vp = &mut self.state.viewport;
            vp.zoom_center = None;
            let target = canvas_rect.center().to_vec2() / vp.zoom - world.to_vec2();
            if smooth_transition {
                vp.pan_target = Some(target);
            } else {
                vp.pan_target = None;
                vp.offset = target;
            }
        }
    }

    /// Pans and zooms with the pointer over `input_rect`, and steps the
    /// camera's animation.
    fn move_camera(&mut self, ui: &egui::Ui, response: &egui::Response, input_rect: egui::Rect, previous_mode: CanvasMode) {
        self.state
            .viewport
            .handle_input(
                response,
                input_rect,
                self.state.space_held || self.state.active_tool == crate::state::Tool::Move,
            );

        let dt = ui.input(|i| i.stable_dt);
        let animating = self
            .state
            .viewport
            .animate(dt, self.state.settings.smooth_zoom);
        // The toolbar was already drawn this frame; refresh its active
        // button even when the zoom snapped without animation.
        if animating || previous_mode != self.state.canvas_mode() {
            ui.ctx().request_repaint();
        }
    }

    /// What the frame's painting reads: the changed cards, the folders'
    /// view, bounds and hidden sets, the cards in view, and what the pointer
    /// rests on.
    fn prepare_frame(&mut self, ui: &egui::Ui, response: &egui::Response, canvas_rect: egui::Rect) {
        // What the Changes panel compares marks the cards that changed.
        let part = crate::probe::scope("canvas: structure marks");
        self.changed_cards = ui::structure_panel::marks(&mut self.state);
        drop(part);
        let part = crate::probe::scope("canvas: folder_view");
        self.state.node_store.view = crate::folder_actions::folder_view(&self.state);
        drop(part);
        profiling::scope!("folder bounds and hidden sets");
        let part = crate::probe::scope("canvas: update_folder_bounds");
        self.update_folder_bounds();
        drop(part);
        let part = crate::probe::scope("canvas: folder visibility");
        let zoom_collapsed = self.semantic_folder_visibility();
        self.state.node_store.view.zoom_collapsed = zoom_collapsed;
        drop(part);
        let part = crate::probe::scope("canvas: refresh_hidden");
        self.state.node_store.refresh_hidden();
        drop(part);
        let part = crate::probe::scope("canvas: prepare_semantic_blocks");
        self.prepare_semantic_blocks(canvas_rect);
        drop(part);
        let _part = crate::probe::scope("canvas: hover");
        self.update_canvas_symbol_hover(ui, response);
        self.update_hover_bar(ui);
    }

    /// The layers over the background, bottom up: folders, the wires below
    /// the nodes, the file nodes, the wires above them, then what floats
    /// over the map.
    fn paint_layers(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, canvas_rect: egui::Rect) {
        let part = crate::probe::scope("canvas: draw_folder_nodes");
        self.draw_folder_nodes(painter);
        drop(part);
        let part = crate::probe::scope("canvas: ports");
        let visibility = crate::edges::edge_store::EdgeVisibility::new(
            &self.state.node_store, &self.state.edge_style,
        );
        let ports = self.collect_ports(&visibility, canvas_rect);
        drop(part);
        // The web of dependencies lies below the nodes; the selection's edges
        // and highlighted backwards edges are drawn over them.
        // Which edges are drawn at all is worked out once for both layers.
        let part = crate::probe::scope("canvas: edge candidates");
        let candidates = edge_renderer::candidates(
            &self.state.edge_store,
            &self.state.node_store,
            &self.state.edge_style,
            &self.state.selection,
            (self.state.settings.node_width, self.state.settings.font_size),
            &visibility,
            matches!(self.state.canvas_mode(), CanvasMode::Module | CanvasMode::Code),
        );
        drop(part);
        let part = crate::probe::scope("canvas: draw_edges below");
        let below = self.draw_edges(painter, &candidates, edge_renderer::EdgeLayer::Below);
        drop(part);
        let part = crate::probe::scope("canvas: draw_file_nodes");
        self.draw_file_nodes(painter, canvas_rect, &ports);
        drop(part);
        let part = crate::probe::scope("canvas: draw_edges above");
        let above = self.draw_edges(painter, &candidates, edge_renderer::EdgeLayer::Above);
        drop(part);
        let part = crate::probe::scope("canvas: hull, ports, pins, tags, legend");
        self.hovered_wire = above.or(below);
        self.draw_overlay_hull(painter);
        self.draw_ports(painter, canvas_rect, &ports);
        // Zoomed out, a name pill on every pinned token (its wires were
        // painted with the others, above the nodes).
        if self.state.viewport.zoom < crate::nodes::lod::THRESHOLDS[0] {
            ui::pin_overlay::paint_pills(painter, &self.pin_marks);
        }
        self.draw_out_of_view_tags(ui, painter, canvas_rect);
        // At the bottom left; above the trace tray when the tray reaches there.
        let room = self.state.above_tray(canvas_rect, canvas_rect.left(), canvas_rect.left() + ui::legend::WIDTH);
        ui::legend::draw(ui, room, &self.state.theme, &mut self.state.legend_open);

        drop(part);
        let _part = crate::probe::scope("canvas: minimap and overlays");
        self.draw_minimap(ui, canvas_rect);
        self.draw_canvas_overlays(painter, canvas_rect);

        // v2 frames the canvas in a thin rounded outline.
        painter.rect_stroke(
            canvas_rect,
            10.0,
            egui::Stroke::new(1.0_f32, self.state.theme.canvas_frame_border),
            egui::StrokeKind::Inside,
        );
    }

    /// The minimap, when it is on; a click on it moves the camera there.
    fn draw_minimap(&mut self, ui: &mut egui::Ui, canvas_rect: egui::Rect) {
        if !self.state.settings.show_minimap {
            return;
        }
        let node_rects = self.collect_node_rects();
        let frames = self.minimap_folder_frames();
        let style = &self.state.look().minimap;
        let room = self.minimap_room(canvas_rect);
        if let Some(world) = self.minimap.draw(ui, &self.state.viewport, style, &node_rects, &frames, room) {
            let vp = &mut self.state.viewport;
            vp.offset = canvas_rect.center().to_vec2() / vp.zoom - world.to_vec2();
            vp.pan_target = None;
        }
    }

    /// A double click on a file or folder at an overview level drills into
    /// the next level there; elsewhere one on a folder's label band or
    /// collapsed box toggles it. Says whether it drilled.
    fn handle_double_click(&mut self, ui: &egui::Ui, response: &egui::Response) -> bool {
        if !response.double_clicked() {
            return false;
        }
        let Some(pos) = response.interact_pointer_pos() else { return false };
        let world_pos = self.state.viewport.screen_to_world(pos);
        let mode = self.state.canvas_mode();
        let store = &self.state.node_store;
        let width = self.state.settings.node_width;
        let font = self.state.settings.font_size;
        let can_drill = match mode {
            CanvasMode::Architecture => store.folder_at_position(world_pos).is_some(),
            CanvasMode::Package | CanvasMode::Module => store.node_at_position(world_pos, width, font).is_some(),
            _ => false,
        };
        if can_drill && let Some(next) = mode.more_detail() {
            crate::workspace::set_detail_level(&mut self.state, next, Some(pos));
            ui.ctx().request_repaint();
            return true;
        } else if let Some(folder) = store.folder_at_position(world_pos) {
            crate::folder_actions::toggle_folder(&mut self.state, folder);
        }
        false
    }

    /// A click on the canvas: on a file, the "Long file" row, a symbol or a
    /// region of code; else a wire, a folder card, or nothing, which clears
    /// the selection.
    fn handle_click(&mut self, ui: &egui::Ui, response: &egui::Response, painter: &egui::Painter) {
        let Some(pos) = response.interact_pointer_pos() else { return };
        let world_pos = self.state.viewport.screen_to_world(pos);
        if let Some(id) = self.state.node_store.node_at_position(
            world_pos,
            self.state.settings.node_width,
            self.state.settings.font_size,
        ) {
            let additive = ui.input(|i| i.modifiers.shift);
            if self.marker_hit(id, world_pos) {
                // The "Long file" row: show the rest of the file.
                workspace::expand_file(&mut self.state, id);
                self.state.selection.select(id);
            } else if let Some(symbol) = self.pick_canvas_symbol(painter, id, pos) {
                let name = symbol.name_span;
                self.state.selection.select_symbol(id, symbol, additive);
                // The click also pins the symbol: the language server
                // answers with its whole graph.
                ui::symbol_pins::pin(Some(ui.ctx()), &mut self.state, id, name.line, name.start_byte, additive);
            } else {
                if additive {
                    self.state.selection.toggle(id);
                } else {
                    self.state.selection.select(id);
                }
                // A click in a region of code (a body, an initializer,
                // call arguments) maps to a token inside or around it.
                if let Some((line, byte)) = self.mapped_token(id, world_pos) {
                    ui::symbol_pins::pin(Some(ui.ctx()), &mut self.state, id, line, byte, additive);
                }
            }
        } else if let Some(wire) = self.hovered_wire {
            // A wire, which runs over the folders: the two files it joins.
            self.state.selection.select_all([wire.source_node, wire.target_node]);
        } else if let Some(id) = self.folder_block_at(world_pos) {
            if ui.input(|i| i.modifiers.shift) {
                self.state.selection.toggle(id);
            } else {
                self.state.selection.select(id);
            }
        } else {
            self.state.selection.clear();
        }
    }

    /// Only a plain left-drag moves the node; right-drag and Space+drag pan the view.
    fn handle_drag(&mut self, ui: &egui::Ui, response: &egui::Response) {
        let dragging_node = response.dragged_by(egui::PointerButton::Primary)
            && !self.state.space_held
            && self.state.active_tool == Tool::Select;
        if dragging_node && response.drag_started_by(egui::PointerButton::Primary) {
            let picked = ui.input(|i| i.pointer.press_origin()).and_then(|pos| {
                let world = self.state.viewport.screen_to_world(pos);
                self.state.node_store.node_at_position(
                    world, self.state.settings.node_width, self.state.settings.font_size,
                ).or_else(|| self.folder_block_at(world))
            });
            match picked {
                Some(id) => self.state.selection.select(id),
                None => self.state.selection.clear(),
            }
        }
        if dragging_node {
            if let Some(id) = self.state.selection.primary {
                let delta = response.drag_delta() / self.state.viewport.zoom;
                self.state.node_store.translate_node(id, delta);
                // Where the user drops it is where it stays.
                if delta != egui::Vec2::ZERO {
                    workspace::pin_moved(&mut self.state, id);
                }
            }
        }
    }

    fn folder_block_at(&self, world: egui::Pos2) -> Option<u64> {
        let store = &self.state.node_store;
        let id = store.folder_block_at_position(world)?;
        let settings = &self.state.settings.folders;
        (store.view_collapsed(id)
            || self.state.canvas_mode().is_overview()
            || (!settings.hide_folders && !(settings.merge_empty && is_pass_through(store, id))))
            .then_some(id)
    }

    fn semantic_folder_visibility(&mut self) -> std::collections::HashSet<u64> {
        let state = &mut self.state;
        let mode = state.canvas_mode();
        let store = &mut state.node_store;
        match mode {
            CanvasMode::Architecture => {
                store.view.revealed_files.clear();
                // The first level that holds more than one thing: wires end on
                // these cards (decision-208).
                crate::folder_actions::architecture_cards(store, state.loaded_dir.as_deref())
            }
            _ => Default::default(),
        }
    }

    fn prepare_semantic_blocks(&mut self, canvas_rect: egui::Rect) {
        let state = &self.state;
        let store = &state.node_store;
        self.semantic_blocks.retain(|id| store.get_file(id).is_some());
        if !matches!(state.canvas_mode(), CanvasMode::Package | CanvasMode::Module | CanvasMode::Code) {
            return;
        }
        let visible = state.viewport.visible_world_rect(canvas_rect);
        for node in store.file_nodes.values().filter(|node| {
            !store.view.hidden_files.contains(&node.id)
                && (node.world_rect(state.settings.node_width, state.settings.font_size).intersects(visible)
                    || ui::pin_overlay::touches(state.lsp.pins.pins(), &node.path))
        }) {
            self.semantic_blocks.prepare(node, code_char_width(state.settings.font_size));
        }
    }

    fn update_folder_bounds(&mut self) {
        self.state.node_store.update_folder_bounds(
            self.state.settings.node_width,
            self.state.settings.font_size,
            self.state.layout_settings.folder_padding,
        );
    }

    /// Where a construct is drawn: its card at Module and Code, else its file.
    fn construct_rect(&self, key: &crate::model::ConstructKey) -> Option<egui::Rect> {
        let node_id = crate::trace::actions::node_of(&self.state, key)?;
        let node = self.state.node_store.get_file(node_id)?;
        let area = semantic_area(&self.state, node);
        let construct = self.state.constructs.read(node_id)?;
        let card = matches!(self.state.canvas_mode(), CanvasMode::Code | CanvasMode::Module)
            .then(|| construct.get(key))
            .flatten()
            .filter(|construct| construct.kind != crate::model::ConstructKind::File)
            .and_then(|construct| self.semantic_blocks.card_starting_at(node_id, construct.decl_line, &area));
        Some(card.unwrap_or(area.file))
    }

    /// The hull of the chosen group of the open walkthrough: an outline in
    /// the group's color around its constructs, with the group's title. It is
    /// drawn over the map and is not part of it.
    fn draw_overlay_hull(&self, painter: &egui::Painter) {
        let Some((index, title, keys)) = self.state.overlays.hull() else { return };
        let rects: Vec<egui::Rect> = keys.iter().filter_map(|key| self.construct_rect(key)).map(|rect| rect.expand(10.0)).collect();
        let outline = crate::overlays::hull(&rects);
        if outline.len() < 3 {
            return;
        }
        let hulls = crate::ui::tokens::tokens().hulls;
        let color = hulls[index % hulls.len()];
        // A glow of wider, fainter strokes under the solid line.
        for (width, alpha) in [(12.0_f32, 0.06), (7.0, 0.12)] {
            painter.add(egui::Shape::closed_line(outline.clone(), egui::Stroke::new(width, color.gamma_multiply(alpha))));
        }
        painter.add(egui::Shape::convex_polygon(outline.clone(), color.gamma_multiply(0.07), egui::Stroke::new(2.0_f32, color)));
        let top = outline.iter().copied().min_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))).unwrap_or(outline[0]);
        if !title.is_empty() {
            painter.text(top - egui::vec2(0.0, 6.0), egui::Align2::LEFT_BOTTOM, title, egui::FontId::proportional(12.5), color);
        }
    }

    /// Out of View: a tag with the file name at the canvas border for every
    /// file holding a pinned entry that is off screen; clicking pans there.
    fn draw_out_of_view_tags(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, canvas_rect: egui::Rect) {
        if !self.state.settings.lsp.out_of_view {
            return;
        }
        let tags = ui::pin_overlay::out_of_view(&self.state, canvas_rect);
        for tag in tags {
            let galley = painter.layout_no_wrap(tag.name.clone(), egui::FontId::proportional(11.0), egui::Color32::WHITE);
            let rect = egui::Rect::from_center_size(tag.at, galley.size() + egui::vec2(14.0, 6.0));
            let rect = rect.translate(egui::vec2(
                (canvas_rect.left() + 4.0 - rect.left()).max(0.0) - (rect.right() - canvas_rect.right() + 4.0).max(0.0),
                0.0,
            ));
            let response = ui.interact(rect, egui::Id::new(("out_of_view", tag.node_id)), egui::Sense::click());
            let fill = if response.hovered() { self.state.theme.control_active } else { self.state.theme.control_bg };
            painter.rect_filled(rect, 6.0, fill);
            painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, self.state.theme.selection), egui::StrokeKind::Inside);
            painter.galley(rect.min + egui::vec2(7.0, 3.0), galley, egui::Color32::WHITE);
            if response.clicked() {
                let vp = &mut self.state.viewport;
                let target = canvas_rect.center().to_vec2() / vp.zoom - tag.world_center.to_vec2();
                if self.state.settings.lsp.smooth_transition {
                    vp.pan_target = Some(target);
                } else {
                    vp.offset = target;
                }
            }
        }
    }

    fn collect_node_rects(&self) -> Vec<egui::Rect> {
        input::frame_node_rects(&self.state)
    }

    /// The folder frames the minimap outlines: the ones the canvas shows as
    /// frames, outer first. None while Hide Folders is on.
    fn minimap_folder_frames(&self) -> Vec<egui::Rect> {
        let store = &self.state.node_store;
        if self.state.settings.folders.hide_folders || self.state.look().minimap.frame.is_none() {
            return Vec::new();
        }
        let root = self.state.loaded_dir.clone().unwrap_or_default();
        let mut frames: Vec<(usize, egui::Rect)> = store
            .folder_nodes
            .iter()
            .filter(|(id, folder)| {
                !store.view.hidden_folders.contains(id) && folder.bounds.is_positive() && !store.layout_collapsed(**id)
            })
            .map(|(&id, folder)| (store.folder_depth(id, &root), folder.bounds))
            .collect();
        frames.sort_by_key(|&(depth, _)| depth);
        frames.into_iter().map(|(_, rect)| rect).collect()
    }

    /// The canvas the minimap sits in the bottom-right corner of: cut above
    /// the trace tray when the tray reaches under the card.
    fn minimap_room(&self, canvas_rect: egui::Rect) -> egui::Rect {
        let width = self.minimap.card_rect(&self.state.look().minimap, canvas_rect).width() + 12.0;
        self.state.above_tray(canvas_rect, canvas_rect.right() - width, canvas_rect.right())
    }

    /// The minimap of this frame: its card and where the world is on it.
    pub fn minimap_geometry(&self) -> Option<(egui::Rect, crate::canvas::minimap::MapTransform)> {
        if !self.state.settings.show_minimap {
            return None;
        }
        let style = &self.state.look().minimap;
        let canvas = self.minimap_room(self.state.canvas_rect);
        let map = self.minimap.transform(style, &self.collect_node_rects(), &self.minimap_folder_frames(), canvas)?;
        Some((self.minimap.card_rect(style, canvas), map))
    }
}
