//! What the Classic canvas draws its own way, after Code Canvas v2: the
//! frame, the name and the collapsed card of a folder, the name and the
//! sticky pill of a file, and what the pointer marks: the word under it and,
//! zoomed out, the tinted region under it. The colors and sizes were
//! measured on the captures in `docs/codecanvas/img`.

use egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind};

use super::look::css_rgba;
use crate::nodes::file_node::HEADER_HEIGHT;

/// Outline of a folder frame.
pub const FOLDER_FRAME: Color32 = Color32::from_rgb(0x3F, 0x3F, 0x3F);
/// A folder's name above its frame.
pub const FOLDER_NAME: Color32 = Color32::from_rgb(0x43, 0x45, 0x4A);
/// Size of a folder's name in world units, before the screen limits.
pub const FOLDER_LABEL_WORLD_PX: f32 = 36.0;
/// Largest a folder's name is drawn, in screen pixels.
pub const FOLDER_LABEL_MAX_PX: f32 = 16.0;

/// A collapsed folder: fill, outline, name and the line under it.
pub const CARD_FILL: Color32 = Color32::from_rgb(0x0C, 0x0C, 0x0E);
pub const CARD_NAME: Color32 = Color32::from_rgb(0xD4, 0xD4, 0xD8);
pub const CARD_DETAIL: Color32 = Color32::from_rgb(0x71, 0x71, 0x7A);
const CARD_ROUNDING: f32 = 6.0;

pub fn card_border() -> Color32 {
    Color32::from_rgba_unmultiplied(0x52, 0x52, 0x5B, 224)
}

/// The size of a folder's name on the screen: its world size at this zoom,
/// never under a floor of 10 to 16 px that Folders › Min Size (0 to 1)
/// chooses, and never over 16 px. The name is readable at any zoom; Min
/// Size raises the floor and never hides the name (decision-91).
pub fn folder_label_px(zoom: f32, min_size: f32) -> f32 {
    let floor = 10.0 + 6.0 * min_size.clamp(0.0, 1.0);
    (FOLDER_LABEL_WORLD_PX * zoom).clamp(floor, FOLDER_LABEL_MAX_PX)
}

/// A folder's frame: an unfilled square outline one pixel wide, the same at
/// every depth. `accent` replaces the grey for a folder with changes;
/// `selected` gives the wider outline of a selected node.
pub fn folder_frame(painter: &Painter, rect: Rect, accent: Option<Color32>, selected: Option<Color32>, fade: f32) {
    let (width, color) = match selected {
        Some(color) => (2.0_f32, color),
        None => (1.0, accent.unwrap_or(FOLDER_FRAME).gamma_multiply(fade)),
    };
    painter.rect_stroke(rect, 0.0, Stroke::new(width, color), StrokeKind::Outside);
}

/// What a collapsed folder's card says and how it is marked.
pub struct FolderCard<'a> {
    pub name: &'a str,
    pub files: usize,
    pub accent: Option<Color32>,
    pub selected: Option<Color32>,
    pub fade: f32,
}

/// A collapsed folder: a neutral rounded card with the folder's name and,
/// when there is room, how many files it holds. The name is about a third
/// of the card's height, shrunk to fit its width, at most 16 px.
pub fn folder_card(painter: &Painter, rect: Rect, zoom: f32, card: FolderCard<'_>) {
    let rounding = (CARD_ROUNDING * zoom).clamp(1.0, CARD_ROUNDING);
    painter.rect_filled(rect, rounding, CARD_FILL.gamma_multiply(card.fade.max(0.5)));
    let (width, color) = match card.selected {
        Some(color) => (2.0_f32, color),
        None => (1.0, card.accent.unwrap_or_else(card_border).gamma_multiply(card.fade)),
    };
    painter.rect_stroke(rect, rounding, Stroke::new(width, color), StrokeKind::Outside);
    let mut name_px = (rect.height() * 0.34).min(FOLDER_LABEL_MAX_PX);
    let name_color = CARD_NAME.gamma_multiply(card.fade);
    let name_width = painter.layout_no_wrap(card.name.to_owned(), egui::FontId::proportional(name_px), name_color).size().x;
    let room = rect.width() - 24.0 * zoom.min(1.0);
    if name_width > room && room > 0.0 {
        name_px *= room / name_width;
    }
    if name_px < 5.0 {
        return;
    }
    let has_detail = name_px * 2.4 <= rect.height();
    let text_x = rect.left() + (12.0 * zoom).clamp(3.0, 12.0);
    let center_y = rect.center().y;
    painter.text(
        egui::pos2(text_x, center_y - if has_detail { 1.0 } else { -name_px * 0.5 }),
        egui::Align2::LEFT_BOTTOM,
        card.name,
        egui::FontId::proportional(name_px),
        name_color,
    );
    if has_detail {
        painter.text(
            egui::pos2(text_x, center_y + 2.0),
            egui::Align2::LEFT_TOP,
            format!("{} files · collapsed", card.files),
            egui::FontId::proportional(name_px * 0.75),
            CARD_DETAIL.gamma_multiply(card.fade),
        );
    }
}

/// A file's name and the text of its sticky pill.
pub const FILE_NAME: Color32 = Color32::from_rgb(0x9B, 0x9B, 0x9B);
/// The size of a file's name, the same at every zoom.
pub const FILE_NAME_PX: f32 = 12.0;
/// The pill a file's name is in while the top of its node is off screen.
pub const PILL_FILL: Color32 = Color32::from_rgb(0x07, 0x07, 0x07);
pub const PILL_BORDER: Color32 = Color32::from_rgb(0x2B, 0x2B, 0x2B);
pub const PILL_ROUNDING: f32 = 4.0;

/// Room under the letters of a name in its line of text, for descenders.
const FILE_NAME_DESCENT: f32 = 2.0;

/// Where the bottom middle of a file's line of text is, so that its letters
/// stand on the bottom of the strip a node keeps free above its code (20
/// world px; measured at zoom 0.6, 0.45 and 0.13). The strip scales with
/// the zoom and the name does not, so the name is inside the strip zoomed
/// in and rises above the node's border as the view zooms out.
pub fn file_label_anchor(node: Rect, zoom: f32) -> Pos2 {
    Pos2::new(node.center().x, node.top() + HEADER_HEIGHT * zoom + FILE_NAME_DESCENT)
}

/// A file's name: one size at every zoom and never shrunk to its node, so
/// it can be read in the overview, where it is wider than the node.
pub fn file_label(painter: &Painter, node: Rect, zoom: f32, name: &str, alpha: f32) {
    painter.text(
        file_label_anchor(node, zoom),
        egui::Align2::CENTER_BOTTOM,
        name,
        egui::FontId::proportional(FILE_NAME_PX),
        FILE_NAME.gamma_multiply(alpha),
    );
}

/// The name of a file whose top scrolled off, in a small dark box at
/// `top`, centered on `center_x`. Returns the box.
pub fn sticky_pill(painter: &Painter, center_x: f32, top: f32, name: &str, alpha: f32) -> Rect {
    let galley = painter.layout_no_wrap(name.to_owned(), egui::FontId::proportional(FILE_NAME_PX), FILE_NAME.gamma_multiply(alpha));
    let size = galley.size() + egui::vec2(16.0, 6.0);
    let pill = Rect::from_center_size(Pos2::new(center_x, top + size.y * 0.5), size);
    painter.rect_filled(pill, PILL_ROUNDING, PILL_FILL.gamma_multiply(alpha));
    painter.rect_stroke(pill, PILL_ROUNDING, Stroke::new(1.0_f32, PILL_BORDER), StrokeKind::Inside);
    painter.galley(pill.min + egui::vec2(8.0, 3.0), galley, FILE_NAME);
    pill
}

/// The band across the line under the pointer: `#3B82F6` at 5%.
pub fn hover_band() -> Color32 {
    css_rgba(0x3B, 0x82, 0xF6, 13)
}

/// The rectangle on the word under the pointer: `#3B82F6` at 30%.
pub fn hover_token() -> Color32 {
    css_rgba(0x3B, 0x82, 0xF6, 77)
}

/// The outline of the tinted region under the pointer, zoomed out.
pub fn region_outline() -> Color32 {
    css_rgba(255, 255, 255, 230)
}

pub const REGION_NAME_PX: f32 = 12.0;
/// The name pill of a hovered region: a dark box with a white border.
pub const REGION_PILL_FILL: Color32 = Color32::from_rgb(0x0C, 0x0C, 0x0E);

/// Outlines the tinted region under the pointer and, when it has a name,
/// writes it in a pill across the region's top edge, inside `within`.
/// Returns the pill.
pub fn region_hover(painter: &Painter, region: Rect, name: Option<&str>, within: Rect) -> Option<Rect> {
    let outline = Stroke::new(1.0_f32, region_outline());
    painter.rect_stroke(region, 0.0, outline, StrokeKind::Outside);
    let name = name.filter(|name| !name.is_empty())?;
    let galley = painter.layout_no_wrap(name.to_owned(), FontId::proportional(REGION_NAME_PX), Color32::WHITE);
    let size = galley.size() + egui::vec2(12.0, 6.0);
    let pill = region_pill(region, size, within);
    painter.rect_filled(pill, 5.0, REGION_PILL_FILL);
    painter.rect_stroke(pill, 5.0, outline, StrokeKind::Inside);
    painter.galley(pill.min + egui::vec2(6.0, 3.0), galley, Color32::WHITE);
    Some(pill)
}

/// Where the name pill of `region` goes: centered on its top edge, a little
/// in from its left, and moved to stay inside `within`.
pub fn region_pill(region: Rect, size: egui::Vec2, within: Rect) -> Rect {
    let wanted = Pos2::new(region.left() + 8.0, region.top() - size.y * 0.5);
    let max = (within.max - size).max(within.min);
    Rect::from_min_size(wanted.clamp(within.min, max), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hover_colors_are_the_reference_blue_at_five_and_thirty_percent() {
        assert_eq!(hover_band().to_array(), [3, 7, 13, 13]);
        assert_eq!(hover_token().to_array(), [18, 39, 74, 77]);
    }

    #[test]
    fn a_region_pill_sits_across_the_top_edge_and_stays_in_view() {
        let within = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 600.0));
        let size = egui::vec2(90.0, 20.0);
        let region = Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(500.0, 400.0));
        let pill = region_pill(region, size, within);
        assert_eq!(pill.size(), size);
        assert_eq!(pill.center().y, region.top(), "half above and half below the edge");
        assert_eq!(pill.left(), region.left() + 8.0);
        // A region that starts above or left of the view keeps its pill on screen.
        let cut = Rect::from_min_max(Pos2::new(-50.0, -120.0), Pos2::new(200.0, 300.0));
        assert_eq!(region_pill(cut, size, within).min, Pos2::new(0.0, 0.0));
        // And one at the right edge does not push it out.
        let right = Rect::from_min_max(Pos2::new(780.0, 100.0), Pos2::new(900.0, 300.0));
        assert_eq!(region_pill(right, size, within).right(), 800.0);
    }

    #[test]
    fn a_file_name_ends_at_the_bottom_of_the_top_strip() {
        let node = Rect::from_min_size(Pos2::new(100.0, 200.0), egui::vec2(420.0, 600.0));
        // Zoomed in the strip is taller than the name: the name is inside the node.
        // (The anchor is the bottom of the line; the letters end 2 px above it.)
        assert_eq!(file_label_anchor(node, 1.0), Pos2::new(310.0, 222.0));
        assert_eq!(file_label_anchor(node, 0.6), Pos2::new(310.0, 214.0));
        // Zoomed out the strip is 2.6 px and the 12 px name is mostly above the border.
        let far = file_label_anchor(node, 0.13);
        assert!((far.y - 204.6).abs() < 1e-3);
        assert!(far.y - FILE_NAME_PX < node.top());
    }

    #[test]
    fn a_folder_name_follows_the_zoom_between_a_floor_and_sixteen_pixels() {
        // Zoomed in, the cap; in between, the world size.
        assert_eq!(folder_label_px(1.0, 0.0), 16.0);
        assert_eq!(folder_label_px(0.4, 0.0), 36.0 * 0.4);
        // Zoomed out as far as the canvas goes, the floor: 10 px with Min Size at 0.
        assert_eq!(folder_label_px(0.02, 0.0), 10.0);
        assert_eq!(folder_label_px(0.13, 0.0), 10.0);
    }

    #[test]
    fn min_size_raises_the_floor_and_never_hides_the_name() {
        assert_eq!(folder_label_px(0.02, 0.5), 13.0);
        assert_eq!(folder_label_px(0.02, 1.0), 16.0);
        assert_eq!(folder_label_px(0.02, 7.0), 16.0, "out of range is clamped");
        for min_size in [0.0, 0.3, 0.6, 1.0] {
            for zoom in [0.02_f32, 0.1, 0.167, 0.5, 2.0] {
                let px = folder_label_px(zoom, min_size);
                assert!((10.0..=16.0).contains(&px), "{zoom} {min_size}: {px}");
            }
        }
    }

    #[test]
    fn the_frame_and_the_name_are_the_measured_greys() {
        assert_eq!(FOLDER_FRAME, Color32::from_rgb(63, 63, 63));
        assert_eq!(FOLDER_NAME, Color32::from_rgb(67, 69, 74));
        // Stored premultiplied, so the channels are only near the measured ones.
        assert_eq!(card_border(), Color32::from_rgba_unmultiplied(0x52, 0x52, 0x5B, 224));
        assert_eq!(card_border().a(), 224);
    }
}
