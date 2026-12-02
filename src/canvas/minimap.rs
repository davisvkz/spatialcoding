use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};

use super::viewport::Viewport;
use crate::ui::tokens::{tokens, with_alpha};

#[derive(Clone)]
pub struct Minimap {
    pub enabled: bool,
    /// The size the user dragged the card to; `None` is the style's own.
    pub size: Option<Vec2>,
}

/// How the minimap of a canvas mode is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapStyle {
    /// One scale for both axes with the content centered (Classic), where
    /// the levels stretch the content over the whole card.
    pub uniform: bool,
    /// The card until the user resizes it.
    pub size: Vec2,
    /// Room between the card and the map.
    pub inset: f32,
    pub rounding: f32,
    pub card: Color32,
    pub card_stroke: Stroke,
    pub node: Color32,
    /// Fill and outline of a folder frame; `None` draws no frames.
    pub frame: Option<(Color32, Stroke)>,
    pub view_fill: Color32,
    pub view_stroke: Stroke,
}

impl MinimapStyle {
    /// The levels: the card of the design tokens, stretched to its size.
    pub fn levels() -> Self {
        let t = tokens();
        Self {
            uniform: false,
            size: Vec2::new(200.0, 150.0),
            inset: 6.0,
            rounding: 10.0,
            card: with_alpha(t.scope_bg, 235),
            card_stroke: Stroke::new(1.0_f32, with_alpha(t.border1, 178)),
            node: with_alpha(t.fg3, 90),
            frame: None,
            view_fill: Color32::TRANSPARENT,
            view_stroke: Stroke::new(1.5_f32, Color32::from_white_alpha(190)),
        }
    }

    /// Classic, measured on the reference: a 240x160 card without a border,
    /// grey blocks for files and thin outlines for folders. The whites are
    /// white at an opacity as the reference's page composites it.
    pub fn classic() -> Self {
        let white = |alpha: u8| super::look::css_rgba(255, 255, 255, alpha);
        Self {
            uniform: true,
            size: Vec2::new(240.0, 160.0),
            inset: 12.0,
            rounding: 8.0,
            card: super::look::css_rgba(0x13, 0x13, 0x14, 245),
            card_stroke: Stroke::NONE,
            node: Color32::from_rgb(0x93, 0x93, 0x9B),
            frame: Some((white(18), Stroke::new(1.0_f32, white(64)))),
            view_fill: white(18),
            view_stroke: Stroke::new(1.5_f32, white(230)),
        }
    }
}

/// Where the world is on the minimap. The drawing and the click read the
/// same transform, so a click goes to the world point drawn under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapTransform {
    /// The extent of the world the map shows.
    pub world: Rect,
    /// Where `world.min` is on the screen.
    origin: Pos2,
    /// Screen pixels per world unit, by axis.
    scale: Vec2,
}

impl MapTransform {
    /// `world` stretched over `inner`: each axis has its own scale.
    pub fn stretched(inner: Rect, world: Rect) -> Self {
        Self { world, origin: inner.min, scale: inner.size() / world.size() }
    }

    /// `world` at one scale, as large as fits in `inner`, centered in it.
    pub fn uniform(inner: Rect, world: Rect) -> Self {
        let scale = (inner.width() / world.width()).min(inner.height() / world.height());
        Self { world, origin: inner.center() - world.size() * scale * 0.5, scale: Vec2::splat(scale) }
    }

    pub fn for_style(style: &MinimapStyle, inner: Rect, world: Rect) -> Self {
        if style.uniform { Self::uniform(inner, world) } else { Self::stretched(inner, world) }
    }

    pub fn to_map(&self, world: Pos2) -> Pos2 {
        self.origin + (world - self.world.min) * self.scale
    }

    pub fn rect_to_map(&self, world: Rect) -> Rect {
        Rect::from_min_max(self.to_map(world.min), self.to_map(world.max))
    }

    /// The world point drawn at `pos`; a point outside the map is the
    /// nearest point of the world's extent.
    pub fn to_world(&self, pos: Pos2) -> Pos2 {
        self.world.clamp(self.world.min + (pos - self.origin) / self.scale)
    }
}

/// Smallest and largest minimap, in screen pixels.
pub const MIN_SIZE: Vec2 = Vec2::new(120.0, 90.0);
pub const MAX_SIZE: Vec2 = Vec2::new(520.0, 400.0);
/// Side of the corner handle that resizes it.
const HANDLE: f32 = 14.0;

/// The size the minimap takes when its top-left corner is dragged by
/// `delta` (up and left grow it), within [`MIN_SIZE`] and [`MAX_SIZE`].
pub fn resized(size: Vec2, delta: Vec2) -> Vec2 {
    (size - delta).clamp(MIN_SIZE, MAX_SIZE)
}

impl Default for Minimap {
    fn default() -> Self {
        Self { enabled: true, size: None }
    }
}

impl Minimap {
    /// The card: in the bottom-right corner of the canvas.
    pub fn card_rect(&self, style: &MinimapStyle, canvas_rect: Rect) -> Rect {
        let size = self.size.unwrap_or(style.size);
        Rect::from_min_size(canvas_rect.max - size - Vec2::splat(6.0), size)
    }

    /// Where the world is drawn on the card, or `None` with nothing to draw.
    /// The extent is that of the nodes and folder frames, with a margin.
    pub fn transform(&self, style: &MinimapStyle, node_rects: &[Rect], frames: &[Rect], canvas_rect: Rect) -> Option<MapTransform> {
        if !self.enabled || node_rects.is_empty() {
            return None;
        }
        let mut world = bounding_rect(node_rects);
        if style.frame.is_some() && !frames.is_empty() {
            world = world.union(bounding_rect(frames));
        }
        let inner = self.card_rect(style, canvas_rect).shrink(style.inset);
        Some(MapTransform::for_style(style, inner, world.expand(100.0)))
    }

    /// Draws the minimap. Returns the world point to center the view on when
    /// the user clicks or drags inside it.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        viewport: &Viewport,
        style: &MinimapStyle,
        node_rects: &[Rect],
        frames: &[Rect],
        canvas_rect: Rect,
    ) -> Option<Pos2> {
        let map = self.transform(style, node_rects, frames, canvas_rect)?;
        let minimap_rect = self.card_rect(style, canvas_rect);
        let inner = minimap_rect.shrink(style.inset);
        let painter = ui.painter_at(minimap_rect);

        // v2 minimap: dark rounded card, light blocks for nodes and a white
        // rounded outline for the viewport.
        painter.rect_filled(minimap_rect, style.rounding, style.card);
        if style.card_stroke != Stroke::NONE {
            painter.rect_stroke(minimap_rect, style.rounding, style.card_stroke, egui::StrokeKind::Inside);
        }

        // Folder frames under the files: outer ones first, as on the canvas.
        if let Some((fill, stroke)) = style.frame {
            for frame in frames {
                let mapped = map.rect_to_map(*frame);
                painter.rect_filled(mapped, 0.0, fill);
                painter.rect_stroke(mapped, 0.0, stroke, egui::StrokeKind::Inside);
            }
        }
        for r in node_rects {
            painter.rect_filled(map.rect_to_map(*r), 1.0, style.node);
        }

        let visible = viewport.visible_world_rect(canvas_rect);
        let vis_rect = map.rect_to_map(visible).intersect(inner);
        if vis_rect.is_positive() {
            if style.view_fill != Color32::TRANSPARENT {
                painter.rect_filled(vis_rect, 3.0, style.view_fill);
            }
            painter.rect_stroke(vis_rect, 3.0, style.view_stroke, egui::StrokeKind::Outside);
        }

        // Click or drag to move the view: the pointer is the new center.
        let response = ui.interact(minimap_rect, egui::Id::new("minimap"), egui::Sense::click_and_drag());
        // The top-left corner resizes the card (it is anchored bottom-right).
        // Registered after the card, so it wins the pointer there.
        let handle = ui.interact(
            Rect::from_min_size(minimap_rect.min, Vec2::splat(HANDLE)),
            egui::Id::new("minimap_resize"),
            egui::Sense::drag(),
        );
        if handle.dragged() {
            self.size = Some(resized(minimap_rect.size(), handle.drag_delta()));
        }
        if handle.hovered() || handle.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
        }
        let target = response
            .interact_pointer_pos()
            .filter(|_| !handle.dragged() && !handle.hovered() && (response.clicked() || response.dragged()));
        // The grip of the resize corner.
        let grip = minimap_rect.left_top() + egui::vec2(6.0, 6.0);
        painter.line_segment(
            [grip + egui::vec2(0.0, 5.0), grip + egui::vec2(5.0, 0.0)],
            Stroke::new(1.0_f32, Color32::from_white_alpha(70)),
        );
        target.map(|pos| map.to_world(pos))
    }
}

fn bounding_rect(rects: &[Rect]) -> Rect {
    let mut min = Pos2::new(f32::MAX, f32::MAX);
    let mut max = Pos2::new(f32::MIN, f32::MIN);

    for r in rects {
        min.x = min.x.min(r.min.x);
        min.y = min.y.min(r.min.y);
        max.x = max.x.max(r.max.x);
        max.y = max.y.max(r.max.y);
    }

    Rect::from_min_max(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_the_top_left_corner_resizes_within_limits() {
        let size = Vec2::new(200.0, 150.0);
        assert_eq!(resized(size, Vec2::new(-50.0, -30.0)), Vec2::new(250.0, 180.0), "up and left grow it");
        assert_eq!(resized(size, Vec2::new(500.0, 500.0)), MIN_SIZE);
        assert_eq!(resized(size, Vec2::new(-900.0, -900.0)), MAX_SIZE);
    }

    #[test]
    fn a_stretched_map_fills_its_area_and_clamps_a_click_at_the_edges() {
        let inner = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(100.0, 50.0));
        let world = Rect::from_min_size(Pos2::new(-100.0, 0.0), Vec2::new(1000.0, 1000.0));
        let map = MapTransform::stretched(inner, world);
        assert_eq!(map.rect_to_map(world), inner, "the world covers the area, whatever its shape");
        assert_eq!(map.to_world(inner.center()), world.center());
        assert_eq!(map.to_world(inner.min), world.min);
        assert_eq!(map.to_world(Pos2::new(9999.0, -50.0)), Pos2::new(world.max.x, world.min.y));
    }

    #[test]
    fn content_keeps_its_aspect_ratio_and_is_centered() {
        let inner = Rect::from_min_size(Pos2::new(20.0, 40.0), Vec2::new(200.0, 100.0));
        // A tall world in a wide area: the height decides the scale.
        let tall = Rect::from_min_size(Pos2::new(-500.0, 300.0), Vec2::new(1000.0, 4000.0));
        let map = MapTransform::uniform(inner, tall);
        let drawn = map.rect_to_map(tall);
        assert!((drawn.height() - 100.0).abs() < 1e-3 && (drawn.width() - 25.0).abs() < 1e-3, "{drawn:?}");
        assert!((drawn.center() - inner.center()).length() < 1e-3, "centered: {drawn:?}");
        // A square of the world is a square of the map.
        let square = map.rect_to_map(Rect::from_min_size(Pos2::new(0.0, 1000.0), Vec2::splat(400.0)));
        assert!((square.width() - square.height()).abs() < 1e-3, "{square:?}");
        // A wide world in the same area: the width decides.
        let wide = Rect::from_min_size(Pos2::ZERO, Vec2::new(8000.0, 1000.0));
        let drawn = MapTransform::uniform(inner, wide).rect_to_map(wide);
        assert!((drawn.width() - 200.0).abs() < 1e-3 && (drawn.height() - 25.0).abs() < 1e-3, "{drawn:?}");
        assert!((drawn.center() - inner.center()).length() < 1e-3);
    }

    #[test]
    fn a_click_maps_back_through_the_same_transform() {
        let inner = Rect::from_min_size(Pos2::new(20.0, 40.0), Vec2::new(200.0, 100.0));
        let world = Rect::from_min_size(Pos2::new(-500.0, 300.0), Vec2::new(1000.0, 4000.0));
        for map in [MapTransform::uniform(inner, world), MapTransform::stretched(inner, world)] {
            for point in [world.center(), world.min, world.max, Pos2::new(-120.0, 2750.0)] {
                let back = map.to_world(map.to_map(point));
                assert!((back - point).length() < 0.01, "{point:?} came back as {back:?}");
            }
        }
        // Beside the centered content of a uniform map, a click is the nearest edge of the world.
        let map = MapTransform::uniform(inner, world);
        let left = map.to_world(Pos2::new(inner.left(), inner.center().y));
        assert!((left.x - world.left()).abs() < 1e-3 && (left.y - world.center().y).abs() < 0.01, "{left:?}");
    }

    #[test]
    fn the_classic_minimap_is_the_measured_card_and_the_levels_one_is_as_it_was() {
        let classic = MinimapStyle::classic();
        assert!(classic.uniform && classic.frame.is_some());
        assert_eq!(classic.size, Vec2::new(240.0, 160.0));
        assert_eq!(classic.node, Color32::from_rgb(0x93, 0x93, 0x9B));
        // A faint white, not the near-additive one of `from_white_alpha`.
        let (fill, stroke) = classic.frame.unwrap();
        assert_eq!(fill.to_array(), [18; 4]);
        assert_eq!(stroke.color.to_array(), [64; 4]);
        let levels = MinimapStyle::levels();
        assert!(!levels.uniform && levels.frame.is_none());
        assert_eq!((levels.size, levels.inset, levels.rounding), (Vec2::new(200.0, 150.0), 6.0, 10.0));
        assert_eq!(levels.view_stroke, Stroke::new(1.5_f32, Color32::from_white_alpha(190)));
        assert_eq!(levels.view_fill, Color32::TRANSPARENT);
    }
}
