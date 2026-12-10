//! The folders on the canvas: directory boxes and their titles, collapsed
//! folder cards and, at Architecture, the directories and file ghosts inside
//! a card.

use std::collections::{HashMap, HashSet};

use super::SpatialCodingApp;
use crate::canvas::card_style;
use crate::canvas::ghosts::{architecture_ghosts, FILE_GHOST_HEIGHT};
use crate::canvas::scope_palette::scope_palette;
use crate::canvas::semantic::{CanvasMode, MIN_LABEL_PX};
use crate::model::Hue;
use crate::nodes::file_node::FileNode;
use crate::nodes::folder_node::FolderNode;
use crate::nodes::node_store::NodeStore;

impl SpatialCodingApp {
    pub(super) fn draw_folder_nodes(&self, painter: &egui::Painter) {
        let store = &self.state.node_store;
        let settings = &self.state.settings.folders;
        let hidden = &store.view.hidden_folders;
        let zoom = self.state.viewport.zoom;
        let root = self.state.loaded_dir.clone().unwrap_or_default();
        let diff_color = crate::ui::tokens::tokens().diff_mod_hi;
        // Outer folders first, so their labels claim space before nested ones.
        // The depth of a folder is read from its path once, not at every
        // comparison of the sort and again for the fog.
        let mut by_depth: Vec<(usize, u64)> = store.folder_nodes.keys().map(|&id| (store.folder_depth(id, &root), id)).collect();
        by_depth.sort_unstable();
        let ids: Vec<u64> = by_depth.iter().map(|&(_, id)| id).collect();
        let look = self.state.look();
        let mode = self.state.canvas_mode();
        // Names are painted after every frame, so a nested frame never covers one.
        let mut titles: Vec<DirectoryTitle> = Vec::new();
        // The title bands given out so far, outer folders first: a nested
        // band moves below them (decision-208).
        let mut taken: Vec<egui::Rect> = Vec::new();
        // The files under each folder drawn as a card, found once per frame
        // by walking up from each file, not by asking every file per card.
        let cards: HashSet<u64> = ids
            .iter()
            .copied()
            .filter(|id| !hidden.contains(id) && (store.layout_collapsed(*id) || store.view.zoom_collapsed.contains(id)))
            .collect();
        let files_in = files_under_cards(store, &cards);
        let files_of = |id: u64| files_in.get(&id).map_or(&[][..], Vec::as_slice);
        // With the trace tray open, a folder card that holds nothing of the
        // trace is veiled as the files are.
        let traced_files = crate::trace::actions::on_canvas(&self.state).filter(|_| mode.is_overview()).map(|trace| trace.nodes());
        let veil = |card: egui::Rect, id: u64| {
            if traced_files.as_ref().is_some_and(|traced| !files_of(id).iter().any(|file| traced.contains(&file.id))) {
                crate::canvas::card_style::paint_veil(painter, self.state.viewport.world_to_screen_rect(card));
            }
        };
        // Architecture draws the directories inside a card too: outer first.
        let mut nested_in: HashMap<u64, Vec<&FolderNode>> = Default::default();
        if mode == CanvasMode::Architecture {
            for &id in &ids {
                let mut above = store.folder_parent(id);
                while let Some(parent) = above {
                    if cards.contains(&parent) {
                        if let Some(folder) = store.get_folder(id) {
                            nested_in.entry(parent).or_default().push(folder);
                        }
                        break;
                    }
                    above = store.folder_parent(parent);
                }
            }
        }
        let nested_of = |id: u64| nested_in.get(&id).map_or(&[][..], Vec::as_slice);
        for (depth, id) in by_depth {
            if hidden.contains(&id) {
                continue;
            }
            let Some(folder) = store.get_folder(id) else { continue };
            if !folder.bounds.is_positive() {
                continue;
            }
            let changed = settings.diff_highlight
                && crate::folder_actions::folder_has_changes(&self.state, id);
            // Zoom Fog: deeper folders fade as the view zooms out.
            let fog = if settings.zoom_fog {
                let depth = depth.max(1) as i32;
                (zoom / 0.5).clamp(0.1, 1.0).powi(depth).max(0.08)
            } else {
                1.0
            };
            if store.layout_collapsed(id) {
                if let Some(card) = folder.collapsed_rect() {
                    self.draw_folder_card(painter, folder, card, files_of(id), nested_of(id), changed, diff_color, fog, &mut taken);
                    veil(card, id);
                }
                continue;
            }
            let screen_rect = self.state.viewport.world_to_screen_rect(folder.bounds);
            if !painter.clip_rect().intersects(screen_rect) {
                continue;
            }
            if store.view.zoom_collapsed.contains(&id) {
                self.draw_folder_card(painter, folder, folder.bounds, files_of(id), nested_of(id), changed, diff_color, fog, &mut taken);
                veil(folder.bounds, id);
                continue;
            }
            // Merge Empty Folders: a folder holding only one folder and no
            // file draws nothing; its child's label carries the path.
            // Hide Folders: no frame and no name (collapsed cards still show).
            if !self.state.canvas_mode().is_overview()
                && (settings.hide_folders || (settings.merge_empty && is_pass_through(store, id))) {
                continue;
            }
            let accent = changed.then_some(diff_color);
            let selected = self.state.selection.is_selected(id).then_some(look.selected_border);
            paint_directory_box(painter, screen_rect, zoom, accent, selected, fog.max(0.35));
            if !settings.show_folder_names {
                continue;
            }
            let parts = if settings.merge_empty { merged_parts(store, id) } else { vec![folder.label.clone()] };
            let namespace = (settings.namespace_view != crate::namespaces::NamespaceView::Folders)
                .then(|| crate::namespaces::folder_namespace(store, id))
                .flatten();
            let Some(band) = card_style::directory_band(screen_rect, zoom).and_then(|band| card_style::band_clear_of(band, &taken, screen_rect)) else {
                continue;
            };
            taken.push(band);
            let Some(text) = crate::namespaces::folder_text(settings.namespace_view, &directory_path(&parts), namespace.as_deref()) else {
                continue;
            };
            let reach = egui::Rect::from_min_size(band.min, egui::vec2(band.width().min(text.chars().count() as f32 * band.height() * 0.5 + 90.0), band.height()));
            if settings.merge_overlapping_labels
                && let Some(existing) = titles.iter_mut().find(|title| title.reach.intersects(reach))
            {
                existing.text.push_str(card_style::DIRECTORY_JOIN);
                existing.text.push_str(&text);
                continue;
            }
            titles.push(DirectoryTitle { band, reach, text, fade: fog });
        }
        for title in titles {
            card_style::paint_directory_header(painter, title.band, zoom, &title.text, None, title.fade);
        }
    }

    /// A collapsed folder is a directory box titled inside; at Architecture it
    /// also shows the directories inside it and a ghost for each file.
    #[allow(clippy::too_many_arguments)]
    fn draw_folder_card(
        &self,
        painter: &egui::Painter,
        folder: &FolderNode,
        world: egui::Rect,
        files: &[&FileNode],
        nested: &[&FolderNode],
        changed: bool,
        diff_color: egui::Color32,
        fog: f32,
        taken: &mut Vec<egui::Rect>,
    ) {
        let look = self.state.look();
        let zoom = self.state.viewport.zoom;
        let screen_rect = self.state.viewport.world_to_screen_rect(world);
        if !painter.clip_rect().intersects(screen_rect) {
            return;
        }
        let accent = changed.then_some(diff_color);
        let selected = self.state.selection.is_selected(folder.id).then_some(look.selected_border);
        paint_directory_box(painter, screen_rect, zoom, accent, selected, fog.max(0.5));
        let collapsed = self.state.node_store.layout_collapsed(folder.id);
        let count = if files.len() == 1 { "1 file".to_owned() } else { format!("{} files", files.len()) };
        let note = if collapsed { format!("{count} · collapsed") } else { count };
        // The band is given out first, so what is inside goes below it, and
        // painted last, so nothing inside covers it.
        let band = card_style::directory_band(screen_rect, zoom).and_then(|band| card_style::band_clear_of(band, taken, screen_rect));
        taken.extend(band);
        let title = |painter: &egui::Painter| {
            if let Some(band) = band {
                card_style::paint_directory_header(painter, band, zoom, &format!("{}/", folder.label), Some(&note), fog);
            }
        };
        if self.state.canvas_mode() != CanvasMode::Architecture {
            title(painter);
            return;
        }
        // Architecture: the directories inside the card, at their own boxes.
        // Their titles are painted after every box, so a box nested at the
        // top of another never covers the outer one's title.
        let inside = painter.with_clip_rect(screen_rect.intersect(painter.clip_rect()));
        let mut nested_titles: Vec<(egui::Rect, &str)> = Vec::new();
        for dir in nested.iter().filter(|dir| dir.bounds.is_positive()) {
            let rect = self.state.viewport.world_to_screen_rect(dir.bounds);
            if rect.width() < 2.0 || rect.height() < 2.0 || !inside.clip_rect().intersects(rect) {
                continue;
            }
            paint_directory_box(&inside, rect, zoom, None, None, fog.max(0.5));
            if let Some(band) = card_style::directory_band(rect, zoom).and_then(|band| card_style::band_clear_of(band, taken, rect)) {
                taken.push(band);
                nested_titles.push((band, dir.label.as_str()));
            }
        }
        for (band, label) in nested_titles {
            card_style::paint_directory_header(&inside, band, zoom, &format!("{label}/"), None, fog);
        }
        // A ghost for each file, where the file is, all of one height.
        let (width, font) = (self.state.settings.node_width, self.state.settings.font_size);
        let ghosts = architecture_ghosts(files.iter().map(|n| (n.file_name(), n.world_rect(width, font))), world, FILE_GHOST_HEIGHT);
        let file_colors = scope_palette(Hue::File);
        for ghost in &ghosts {
            let rect = self.state.viewport.world_to_screen_rect(ghost.rect);
            if rect.width() < 1.0 || rect.height() < 1.0 || !painter.clip_rect().intersects(rect) {
                continue;
            }
            painter.rect(
                rect,
                1.0,
                file_colors.bg.gamma_multiply(fog.max(0.5)),
                egui::Stroke::new((zoom * 8.0).clamp(0.5, 1.0), file_colors.border.gamma_multiply(fog.max(0.5))),
                egui::StrokeKind::Inside,
            );
            if rect.height() >= MIN_LABEL_PX + 3.0 && rect.width() >= 24.0 {
                // At a size that can be read, cut by the ghost when too long.
                let size = (rect.height() * 0.4).clamp(MIN_LABEL_PX, 13.0);
                painter.with_clip_rect(rect.intersect(painter.clip_rect())).text(
                    rect.left_top() + egui::vec2(3.0, 2.0),
                    egui::Align2::LEFT_TOP,
                    &ghost.label,
                    egui::FontId::proportional(size),
                    file_colors.color.gamma_multiply(fog.max(0.5)),
                );
            }
        }
        title(painter);
    }
}

/// A folder that only holds one folder and no file of its own: with Merge
/// Empty Folders it draws nothing and its child's label says both names.
pub(super) fn is_pass_through(store: &NodeStore, id: u64) -> bool {
    let Some(folder) = store.get_folder(id) else { return false };
    if folder.file_count > 0 {
        return false;
    }
    store.nested_folders(id) == 1
}

/// The title of a directory waiting to be painted over the frames.
struct DirectoryTitle {
    band: egui::Rect,
    /// How far the text goes: what a later title must not cover.
    reach: egui::Rect,
    text: String,
    fade: f32,
}

/// A directory's names as a level writes them: `crates/ › ignore/`.
fn directory_path(parts: &[String]) -> String {
    parts.iter().map(|part| format!("{part}/")).collect::<Vec<_>>().join(card_style::DIRECTORY_JOIN)
}

/// A directory at a semantic level: its content on the well of the
/// directory recipe, inside a square outline. `accent` colors the outline of
/// a directory with changes and `selected` that of a selected one.
fn paint_directory_box(painter: &egui::Painter, rect: egui::Rect, zoom: f32, accent: Option<egui::Color32>, selected: Option<egui::Color32>, fade: f32) {
    let dir = scope_palette(Hue::Directory);
    let width = (2.0 * zoom).clamp(1.0, 2.0);
    painter.rect_filled(rect, 0.0, dir.well.gamma_multiply(fade));
    let stroke = match selected {
        Some(color) => egui::Stroke::new(width + 1.0, color),
        None => egui::Stroke::new(width, accent.unwrap_or(dir.border).gamma_multiply(fade)),
    };
    painter.rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Outside);
}

/// A folder's label and the pass-through folders above it, outermost first.
fn merged_parts(store: &NodeStore, id: u64) -> Vec<String> {
    let mut parts = vec![store.get_folder(id).map(|f| f.label.clone()).unwrap_or_default()];
    let mut parent = store.folder_parent(id);
    while let Some(p) = parent {
        if !is_pass_through(store, p) {
            break;
        }
        if let Some(f) = store.get_folder(p) {
            parts.push(f.label.clone());
        }
        parent = store.folder_parent(p);
    }
    parts.reverse();
    parts
}

/// The files under each of the folders in `cards`, by walking up from each
/// file: a file counts for every card above it.
fn files_under_cards<'a>(
    store: &'a NodeStore,
    cards: &HashSet<u64>,
) -> HashMap<u64, Vec<&'a FileNode>> {
    let mut map: HashMap<u64, Vec<&FileNode>> = Default::default();
    if cards.is_empty() {
        return map;
    }
    for file in store.file_nodes.values() {
        let mut folder = store.file_folder(file.id);
        while let Some(id) = folder {
            if cards.contains(&id) {
                map.entry(id).or_default().push(file);
            }
            folder = store.folder_parent(id);
        }
    }
    map
}
