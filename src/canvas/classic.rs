//! What the Classic canvas draws its own way, after Code Canvas v2: the
//! frame, the name and the collapsed card of a folder. The colors and sizes
//! were measured on the captures in `docs/codecanvas/img`.

use egui::{Color32, Painter, Rect, Stroke, StrokeKind};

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

#[cfg(test)]
mod tests {
    use super::*;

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
