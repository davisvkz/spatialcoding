//! The ports of the file nodes: where the wires meet the code, as a circle
//! on the node's border.

use std::collections::{HashMap, HashSet};

use super::level::code_rows;
use super::SpatialCodingApp;
use crate::canvas::semantic::CanvasMode;
use crate::edges::ports::{self, Port, PortKind, PortSide};
use crate::nodes::file_node::line_height;
use crate::nodes::lod::LodLevel;

impl SpatialCodingApp {
    /// Ports of this frame, or none while they are off or nodes are blocks.
    pub(super) fn collect_ports(&self, visibility: &crate::edges::edge_store::EdgeVisibility, canvas_rect: egui::Rect) -> HashMap<u64, Vec<Port>> {
        let state = &self.state;
        if state.canvas_mode().is_overview() || state.canvas_mode() == CanvasMode::Module
            || !state.edge_style.show_ports
            || !LodLevel::from_zoom(state.viewport.zoom).draws_code()
        {
            return HashMap::new();
        }
        // Only a node in view draws its ports and their rows (`draw_ports`,
        // `draw_file_nodes`), and one hidden in a collapsed folder shows none.
        let (width, font) = (state.settings.node_width, state.settings.font_size);
        let visible_world = state.viewport.visible_world_rect(canvas_rect);
        let hidden = &state.node_store.view.hidden_files;
        let in_view: HashSet<u64> = state
            .node_store
            .file_nodes
            .values()
            .filter(|node| !hidden.contains(&node.id) && node.world_rect(width, font).intersects(visible_world))
            .map(|node| node.id)
            .collect();
        ports::collect_visible_ports(&state.edge_store, &state.node_store, &state.edge_style, &state.selection, (width, font), visibility, Some(&in_view))
    }

    /// Port circles on the node borders, over the edge ends they collect.
    pub(super) fn draw_ports(
        &self,
        painter: &egui::Painter,
        canvas_rect: egui::Rect,
        ports: &HashMap<u64, Vec<Port>>,
    ) {
        let viewport = &self.state.viewport;
        let font_size = self.state.settings.font_size;
        let radius = (line_height(font_size) * viewport.zoom * 0.3).clamp(2.5, 6.0);
        let visible_world = viewport.visible_world_rect(canvas_rect);
        for (id, node_ports) in ports {
            let Some(node) = self.state.node_store.get_file(*id) else { continue };
            let world_rect = node.world_rect(self.state.settings.node_width, font_size);
            if !world_rect.intersects(visible_world) {
                continue;
            }
            let rows = code_rows(&self.state, &self.semantic_blocks, node);
            for port in node_ports {
                let Some(row) = rows.row(port.line) else { continue };
                let center = match port.side {
                    PortSide::Left => row.left_center(),
                    PortSide::Right => row.right_center(),
                };
                painter.circle(
                    center,
                    radius,
                    port_color(&self.state.edge_style, port),
                    egui::Stroke::new(1.5_f32, self.state.look().node_bg),
                );
            }
        }
    }
}

/// Fill of a port and its row band: the import or symbol color, brighter
/// when the port carries the selection.
fn port_color(style: &crate::edges::style::EdgeStyleConfig, port: &Port) -> egui::Color32 {
    let rgb = match port.kind {
        PortKind::Import => style.import_port_color,
        PortKind::Symbol => style.symbol_port_color,
    };
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8;
    let color = egui::Color32::from_rgb(byte(rgb[0]), byte(rgb[1]), byte(rgb[2]));
    if port.emphasized {
        color.lerp_to_gamma(egui::Color32::WHITE, 0.35)
    } else {
        color
    }
}
