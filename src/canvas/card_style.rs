//! Painting helpers of the scope cards: the side stripe, the hatching of a
//! constructor, the dashed outline of an inferred scope, the focus ring and
//! the folded corner of a file. They only draw; which card gets which is
//! decided by the caller from the construct and the detail level.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

use crate::model::{Access, Construct, ConstructKind};
use crate::ui::icons;

use super::scope_palette::ScopePalette;
use crate::ui::tokens::{
    FILE_FOLD, FOCUS_RING_GAP, FOCUS_RING_WIDTH, HATCH_ALPHA, HATCH_PERIOD, HATCH_STROKE, LevelGeometry, tokens,
};

/// Width in screen pixels of a card's side stripe: the field stripe for a
/// field or a variant, the function stripe for the rest.
pub fn stripe_width(kind: ConstructKind, geometry: LevelGeometry, zoom: f32) -> f32 {
    let world = match kind {
        ConstructKind::Field | ConstructKind::Variant => geometry.field_stripe,
        _ => geometry.stripe,
    };
    geometry.px(world, zoom)
}

/// Whether the design draws the construct as a constructor (a hatched card).
/// The model has no constructor kind: a function or method named `new` is
/// the approximation, which is what the reference map hatches.
pub fn is_constructor(construct: &Construct) -> bool {
    matches!(construct.kind, ConstructKind::Function | ConstructKind::Method) && construct.name == "new"
}

/// The stripe along the left edge of `rect`, inside its border.
pub fn paint_stripe(painter: &Painter, rect: Rect, width: f32, color: Color32) {
    if width < 1.0 || rect.width() <= width * 3.0 || rect.height() < 2.0 {
        return;
    }
    let stripe = Rect::from_min_max(rect.min, Pos2::new(rect.left() + width, rect.bottom()));
    painter.rect_filled(stripe, 0.0, color);
}

/// Diagonal stripes at 45° across `rect`, clipped to it: the constructor's
/// texture. Skipped when the period would be under 3 px (too small to read).
pub fn paint_hatch(painter: &Painter, rect: Rect, zoom: f32, color: Color32) {
    let period = HATCH_PERIOD * zoom;
    if period < 3.0 || !rect.is_positive() || !painter.clip_rect().intersects(rect) {
        return;
    }
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let stroke = Stroke::new((HATCH_STROKE * zoom).max(1.0), color.gamma_multiply(HATCH_ALPHA as f32 / 255.0 * 2.5));
    let (width, height) = (rect.width(), rect.height());
    let lines = ((width + height) / period).ceil() as usize;
    // One line is far more than a frame needs at any zoom; bail out instead.
    if lines > 400 {
        return;
    }
    for i in 0..=lines {
        let x = rect.left() - height + i as f32 * period;
        clip.line_segment([Pos2::new(x, rect.bottom()), Pos2::new(x + height, rect.top())], stroke);
    }
}

/// What a card's title says: the glyph of its kind, its name, the word for
/// its kind and, when it has one, its visibility.
#[derive(Debug, Clone, Copy)]
pub struct HeaderLabel<'a> {
    pub icon: Option<&'static str>,
    pub name: &'a str,
    pub kind: &'static str,
    pub access: Option<&'static str>,
    /// What is said after the kind: `+ 2 impls` for a type and its impls.
    pub note: Option<&'a str>,
    /// The condition the construct is compiled under: `cfg(test)`.
    pub gate: Option<&'a str>,
}

impl<'a> HeaderLabel<'a> {
    pub fn of(construct: &'a Construct) -> Self {
        let kind = if is_constructor(construct) { "constructor" } else { construct.kind.label() };
        Self {
            icon: icons::construct_icon(construct.kind),
            name: if construct.name.is_empty() { kind } else { &construct.name },
            kind,
            access: match construct.access {
                Access::Public => Some("PUBLIC"),
                Access::CratePublic => Some("CRATE PUBLIC"),
                Access::Private | Access::Unknown => None,
            },
            note: None,
            gate: construct.gate.as_deref(),
        }
    }

    /// The same title with a note after the kind.
    pub fn with_note(mut self, note: Option<&'a str>) -> Self {
        self.note = note;
        self
    }
}

/// The smallest size the small print of a title is drawn at.
const SMALL_PRINT_PX: f32 = 9.0;

/// The title of a card in `header`: the icon, the name in the construct's
/// text color, the kind in small monospace and the visibility in green. The
/// name is on a line of its own when the header is tall enough for two.
/// `name_size` is the size of the name on the screen; the caller does not
/// call this for a header too small to read. The canvas and the trace tray
/// both draw their cards' titles with it.
pub fn paint_header(
    painter: &Painter,
    header: Rect,
    name_size: f32,
    zoom: f32,
    capitals: bool,
    label: HeaderLabel<'_>,
    palette: ScopePalette,
) {
    let height = header.height();
    let small_size = (name_size * 0.76).max(SMALL_PRINT_PX);
    let two_lines = height >= name_size + small_size + 4.0;
    let pad = (7.0 * zoom).clamp(4.0, 10.0);
    let mut x = header.left() + pad;
    if let Some(glyph) = label.icon {
        let size = (name_size * 1.25).min(height * 0.9);
        let family = egui::FontFamily::Name(icons::ICON_FAMILY.into());
        let used = painter.text(
            Pos2::new(x, header.center().y),
            egui::Align2::LEFT_CENTER,
            glyph,
            egui::FontId::new(size, family),
            palette.color,
        );
        x = used.right() + pad * 0.7;
    }
    let kind = if capitals { label.kind.to_uppercase() } else { label.kind.to_owned() };
    let small = egui::FontId::monospace(small_size);
    let name_font = egui::FontId::proportional(name_size);
    let name = if label.name.is_empty() { label.kind } else { label.name };
    let (name_at, kind_at) = if two_lines {
        let gap = (height - name_size - small_size) / 3.0;
        let name_y = header.top() + gap + name_size * 0.5;
        (Pos2::new(x, name_y), Pos2::new(x, name_y + name_size * 0.5 + gap * 0.6 + small_size * 0.5))
    } else {
        let at = Pos2::new(x, header.center().y);
        let used = painter.text(at, egui::Align2::LEFT_CENTER, name, name_font.clone(), Color32::TRANSPARENT);
        (at, Pos2::new(used.right() + pad, at.y))
    };
    painter.text(name_at, egui::Align2::LEFT_CENTER, name, name_font, palette.text);
    // On one line the small print needs the room the name leaves.
    if !two_lines && kind_at.x > header.right() - pad {
        return;
    }
    let mut after = kind_at.x;
    if two_lines || name != label.kind {
        let used = painter.text(kind_at, egui::Align2::LEFT_CENTER, &kind, small.clone(), palette.color);
        after = used.right() + pad;
    }
    // A type says how many impls go with it.
    if let Some(note) = label.note {
        let used = painter.text(Pos2::new(after, kind_at.y), egui::Align2::LEFT_CENTER, note, small.clone(), palette.color);
        after = used.right() + pad;
    }
    if let Some(access) = label.access {
        let used = painter.text(Pos2::new(after, kind_at.y), egui::Align2::LEFT_CENTER, access, small.clone(), tokens().success);
        after = used.right() + pad;
    }
    // The condition a gated item is compiled under, in the warning color.
    if let Some(gate) = label.gate {
        painter.text(Pos2::new(after, kind_at.y), egui::Align2::LEFT_CENTER, gate, small, tokens().warning);
    }
}

/// The dot at the top right of a card that changed: green for a scope that
/// was added, ochre for one that was modified.
pub fn paint_diff_dot(painter: &Painter, rect: Rect, size: f32, change: crate::git::structural::ChangeState) {
    use crate::git::structural::ChangeState;
    let t = tokens();
    let color = match change {
        ChangeState::Added => t.diff_add_hi,
        ChangeState::Modified => t.diff_mod_hi,
        ChangeState::Removed => t.diff_del_hi,
    };
    let radius = (size * 0.5).clamp(3.0, 7.0);
    let center = Pos2::new(rect.right() - radius - 4.0, rect.top() + radius + 4.0);
    painter.circle(center, radius, color, Stroke::new(1.0_f32, t.bg0));
}

/// The veil over a card that is not part of what is being read.
pub fn paint_veil(painter: &Painter, rect: Rect) {
    painter.rect_filled(rect, 2.0, tokens().bg2.gamma_multiply(VEIL_ALPHA));
}

/// How much of a dimmed card the veil hides.
pub const VEIL_ALPHA: f32 = 0.55;

/// A dashed outline, for a scope that is inferred and not written in the code.
pub fn paint_dashed_rect(painter: &Painter, rect: Rect, stroke: Stroke) {
    let dash = (6.0 * stroke.width).max(4.0);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    for pair in corners.windows(2) {
        painter.add(Shape::dashed_line(&[pair[0], pair[1]], stroke, dash, dash * 0.6));
    }
}

/// The ring around the focused scope: outside the card, with a gap.
pub fn paint_focus_ring(painter: &Painter, rect: Rect, zoom: f32) {
    paint_ring(painter, rect, zoom, tokens().focus);
}

/// A ring of `color` around a card, outside it and with a gap: the focus
/// color for the selection, gold for the construct being traced.
pub fn paint_ring(painter: &Painter, rect: Rect, zoom: f32, color: Color32) {
    let gap = (FOCUS_RING_GAP * zoom).max(1.0);
    painter.rect_stroke(
        rect.expand(gap),
        3.0,
        Stroke::new((FOCUS_RING_WIDTH * zoom).max(1.5), color),
        StrokeKind::Outside,
    );
}

/// The folded top-right corner of a file card: a triangle in the corner and
/// the crease across it. Nothing is cut out of the card, so the fold looks
/// the same over the canvas and over a folder.
pub fn paint_file_fold(painter: &Painter, rect: Rect, zoom: f32, fold: Color32) {
    let size = (FILE_FOLD * zoom).min(rect.width() * 0.4).min(rect.height() * 0.4);
    if size < 3.0 {
        return;
    }
    let (right, top) = (rect.right(), rect.top());
    let crease = [Pos2::new(right - size, top), Pos2::new(right, top + size)];
    painter.add(Shape::convex_polygon(
        vec![crease[0], Pos2::new(right - size, top + size), crease[1]],
        fold.gamma_multiply(0.55),
        Stroke::NONE,
    ));
    painter.line_segment(crease, Stroke::new(1.0_f32, fold));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn construct(kind: ConstructKind, name: &str, access: Access) -> Construct {
        let mut found = crate::analysis::scopes::extract(std::path::Path::new("lib.rs"), "pub struct S;\n")
            .into_iter()
            .find(|c| c.kind == ConstructKind::Struct)
            .expect("a struct");
        (found.kind, found.name, found.access) = (kind, name.to_owned(), access);
        found
    }

    #[test]
    fn a_title_names_the_construct_its_kind_and_its_visibility() {
        let method = construct(ConstructKind::Method, "read", Access::Public);
        let label = HeaderLabel::of(&method);
        assert_eq!((label.name, label.kind, label.access), ("read", "method", Some("PUBLIC")));
        assert!(label.icon.is_some());
        // A function called `new` is the constructor of the design.
        let new = construct(ConstructKind::Function, "new", Access::CratePublic);
        let label = HeaderLabel::of(&new);
        assert_eq!((label.name, label.kind, label.access), ("new", "constructor", Some("CRATE PUBLIC")));
        // Without a name the kind stands for it, and a private one has no badge.
        let nameless = construct(ConstructKind::Impl, "", Access::Private);
        let label = HeaderLabel::of(&nameless);
        assert_eq!((label.name, label.access), (label.kind, None));
        // A note and the construct's condition ride along.
        let mut gated = construct(ConstructKind::Struct, "S", Access::Public);
        gated.gate = Some("cfg(test)".into());
        let label = HeaderLabel::of(&gated).with_note(Some("+ 2 impls"));
        assert_eq!((label.note, label.gate), (Some("+ 2 impls"), Some("cfg(test)")));
        assert_eq!(HeaderLabel::of(&method).gate, None);
    }

    #[test]
    fn fields_and_variants_have_the_wider_stripe() {
        let code = LevelGeometry::CODE;
        assert_eq!(stripe_width(ConstructKind::Method, code, 1.0), 4.0);
        assert_eq!(stripe_width(ConstructKind::Field, code, 1.0), 6.0);
        assert_eq!(stripe_width(ConstructKind::Variant, code, 1.0), 6.0);
        // At Module the stripe is 12 px × 0.3, scaled by the zoom.
        let module = stripe_width(ConstructKind::Method, LevelGeometry::MODULE, 1.0);
        assert!((module - 3.6).abs() < 1e-5);
    }
}
