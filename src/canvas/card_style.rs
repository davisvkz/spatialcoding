//! Painting helpers of the scope cards: the side stripes, the hatching of a
//! constructor, the dashed outline of an inferred scope, the focus ring and
//! the folded corner of a file. They only draw; which card gets which is
//! decided by the caller from the construct and the detail level.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};

use crate::model::{Access, Construct, ConstructKind, Hue};
use crate::ui::icons;

use super::scope_palette::{ScopePalette, scope_palette};
use super::semantic::MIN_LABEL_PX;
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

/// Which edges of a card have a stripe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripeSides {
    /// A container (a type, an impl, a trait, a module) and a row of code.
    None,
    /// A field or a variant.
    Left,
    /// A function or a method.
    Both,
}

impl StripeSides {
    pub fn of(kind: ConstructKind) -> Self {
        match kind {
            ConstructKind::Function | ConstructKind::Method => Self::Both,
            ConstructKind::Field | ConstructKind::Variant => Self::Left,
            _ => Self::None,
        }
    }

    /// The room the stripes of `width` take at the left and at the right.
    pub fn insets(self, width: f32) -> (f32, f32) {
        match self {
            Self::None => (0.0, 0.0),
            Self::Left => (width, 0.0),
            Self::Both => (width, width),
        }
    }
}

/// Whether the design draws the construct as a constructor (a hatched card).
/// The model has no constructor kind: a function or method named `new` is
/// the approximation, which is what the reference map hatches.
pub fn is_constructor(construct: &Construct) -> bool {
    constructor_named(construct.kind, &construct.name)
}

/// [`is_constructor`] for a card that only knows its kind and its name.
pub fn constructor_named(kind: ConstructKind, name: &str) -> bool {
    matches!(kind, ConstructKind::Function | ConstructKind::Method) && name == "new"
}

/// The word and the glyph of a card's title: `constructor` and a hammer for
/// a constructor, the kind's own for the rest.
pub fn title_of(kind: ConstructKind, name: &str) -> (&'static str, Option<&'static str>) {
    if constructor_named(kind, name) {
        ("constructor", Some(icons::KIND_CONSTRUCTOR))
    } else {
        (kind.title(), icons::construct_icon(kind))
    }
}

/// The stripes along the edges of `rect`, inside its border: on the left, or
/// on both sides.
pub fn paint_stripe(painter: &Painter, rect: Rect, width: f32, sides: StripeSides, color: Color32) {
    if sides == StripeSides::None || width < 1.0 || rect.width() <= width * 3.0 || rect.height() < 2.0 {
        return;
    }
    painter.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.left() + width, rect.bottom())), 0.0, color);
    if sides == StripeSides::Both {
        painter.rect_filled(Rect::from_min_max(Pos2::new(rect.right() - width, rect.top()), rect.max), 0.0, color);
    }
}

/// The color of a constructor's hatching over its card: the hue's stroke
/// color at the design's alpha.
pub fn hatch_color(palette: ScopePalette) -> Color32 {
    palette.color.gamma_multiply(HATCH_ALPHA as f32 / 255.0)
}

/// Diagonal stripes at 45° across `rect`, clipped to it, falling to the
/// right: the constructor's texture. The period and the width are measured
/// across the stripes. Skipped when the period would be under 3 px (too
/// small to read).
pub fn paint_hatch(painter: &Painter, rect: Rect, zoom: f32, color: Color32) {
    let period = HATCH_PERIOD * zoom;
    if period < 3.0 || !rect.is_positive() || !painter.clip_rect().intersects(rect) {
        return;
    }
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let stroke = Stroke::new((HATCH_STROKE * zoom).max(1.0), color);
    let (width, height) = (rect.width(), rect.height());
    // Along the top edge, stripes 45° apart by `period` are √2 times as far.
    let step = period * std::f32::consts::SQRT_2;
    let lines = ((width + height) / step).ceil() as usize;
    // One line is far more than a frame needs at any zoom; bail out instead.
    if lines > 400 {
        return;
    }
    for i in 0..=lines {
        let x = rect.left() - height + i as f32 * step;
        clip.line_segment([Pos2::new(x, rect.top()), Pos2::new(x + height, rect.bottom())], stroke);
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
        let (kind, icon) = title_of(construct.kind, &construct.name);
        Self {
            icon,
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

/// The title of a card in `header`: the icon and the kind in the construct's
/// color, the name near white, the visibility in green. The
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
    painter.text(name_at, egui::Align2::LEFT_CENTER, name, name_font, tokens().fg1);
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

/// The title of a file card: the file icon, the name and the word `file`,
/// in the neutral palette of a file. The same at every semantic level.
pub fn paint_file_header(painter: &Painter, header: Rect, name_size: f32, zoom: f32, name: &str) {
    let label = HeaderLabel { icon: Some(icons::FILE), name, kind: "file", access: None, note: None, gate: None };
    paint_header(painter, header, name_size, zoom, false, label, scope_palette(Hue::File));
}

/// What joins the names of directories that share a title: `crates/ › ignore/`.
pub const DIRECTORY_JOIN: &str = " › ";

/// The title band of a directory box: a strip inside its top, as tall as
/// the header a layout reserves there and never too short for a label.
/// `None` for a box too small to carry a title.
pub fn directory_band(rect: Rect, zoom: f32) -> Option<Rect> {
    let height = (crate::nodes::folder_node::FOLDER_HEADER_HEIGHT * zoom).max(MIN_LABEL_PX + 1.0);
    (rect.height() >= height * 1.5 && rect.width() >= 24.0)
        .then(|| Rect::from_min_size(rect.min, egui::vec2(rect.width(), height)))
}

/// `band` moved down until it covers none of the bands `taken` already, and
/// `None` when it would then leave `within`, the box it titles. At the zoom
/// of a whole project a band is taller on screen than the room the layout
/// keeps for it, so the band of a directory nested at the top of another
/// would fall on the outer one's (decision-208).
pub fn band_clear_of(band: Rect, taken: &[Rect], within: Rect) -> Option<Rect> {
    let mut band = band;
    // Each step moves below one band; there are never more steps than bands.
    for _ in 0..=taken.len() {
        let Some(below) = taken.iter().filter(|t| t.intersects(band) && t.bottom() > band.top()).map(|t| t.bottom()).reduce(f32::max) else {
            return (band.bottom() <= within.bottom()).then_some(band);
        };
        band = band.translate(egui::vec2(0.0, below - band.top()));
    }
    None
}

/// The title of a directory, in its band: the folder icon, the name ending
/// in `/`, the word `directory` and, for a collapsed one, a note with its
/// file count. The band is the fill of the directory recipe, lighter than
/// the well the content is on.
pub fn paint_directory_header(painter: &Painter, band: Rect, zoom: f32, name: &str, note: Option<&str>, fade: f32) {
    let dir = scope_palette(Hue::Directory);
    let clip = painter.with_clip_rect(band.intersect(painter.clip_rect()));
    clip.rect_filled(band, 0.0, dir.bg.gamma_multiply(fade));
    let name_size = (band.height() * 0.5).clamp(MIN_LABEL_PX, 14.0);
    let label = HeaderLabel { icon: Some(icons::FOLDER), name, kind: "directory", access: None, note, gate: None };
    let palette = ScopePalette { color: dir.color.gamma_multiply(fade), ..dir };
    paint_header(&clip, band, name_size, zoom, false, label, palette);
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

    #[test]
    fn a_band_moves_below_the_bands_it_would_cover_and_gives_up_out_of_its_box() {
        let r = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h));
        let outer = r(0.0, 0.0, 200.0, 12.0);
        let card = r(10.0, 4.0, 80.0, 100.0);
        // Under the outer band, at the top of what is left.
        assert_eq!(band_clear_of(r(10.0, 4.0, 80.0, 12.0), &[outer], card), Some(r(10.0, 12.0, 80.0, 12.0)));
        // Below two stacked bands.
        let middle = r(5.0, 12.0, 100.0, 12.0);
        assert_eq!(band_clear_of(r(10.0, 4.0, 80.0, 12.0), &[outer, middle], card), Some(r(10.0, 24.0, 80.0, 12.0)));
        // Beside a band it does not touch, it stays.
        assert_eq!(band_clear_of(r(300.0, 4.0, 50.0, 12.0), &[outer], r(300.0, 4.0, 50.0, 100.0)), Some(r(300.0, 4.0, 50.0, 12.0)));
        // No room left in its box: no title.
        assert_eq!(band_clear_of(r(10.0, 4.0, 80.0, 12.0), &[outer], r(10.0, 4.0, 80.0, 14.0)), None);
    }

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
        assert_eq!(label.icon, Some(icons::KIND_CONSTRUCTOR), "a hammer, not the function glyph");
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
    fn a_trait_impl_is_titled_trait_impl() {
        let of_trait = construct(ConstructKind::TraitImpl, "Display for S", Access::Unknown);
        assert_eq!(HeaderLabel::of(&of_trait).kind, "trait impl");
        assert_eq!(HeaderLabel::of(&construct(ConstructKind::Impl, "S", Access::Unknown)).kind, "impl");
        // Blocks are matched to constructs by the label, which stays `impl`.
        assert_eq!(ConstructKind::TraitImpl.label(), "impl");
        assert_eq!(title_of(ConstructKind::TraitImpl, "new"), ("trait impl", Some(icons::KIND_TRAIT_IMPL)));
    }

    #[test]
    fn callables_have_a_stripe_on_both_sides_and_fields_on_the_left() {
        use ConstructKind as K;
        for kind in [K::Function, K::Method] {
            assert_eq!(StripeSides::of(kind), StripeSides::Both, "{kind:?}");
        }
        for kind in [K::Field, K::Variant] {
            assert_eq!(StripeSides::of(kind), StripeSides::Left, "{kind:?}");
        }
        for kind in [K::Struct, K::Enum, K::Trait, K::Impl, K::TraitImpl, K::Module, K::TypeAlias, K::Const, K::Import] {
            assert_eq!(StripeSides::of(kind), StripeSides::None, "{kind:?}");
        }
        assert_eq!(StripeSides::Both.insets(4.0), (4.0, 4.0));
        assert_eq!(StripeSides::Left.insets(6.0), (6.0, 0.0));
        assert_eq!(StripeSides::None.insets(6.0), (0.0, 0.0));
    }

    #[test]
    fn the_hatch_is_the_stroke_color_at_the_design_alpha() {
        // Measured on d12-code.png: #313C4E over the method card's #282E38.
        let palette = crate::canvas::scope_palette::scope_palette(crate::model::Hue::Method);
        let hatch = hatch_color(palette);
        let over = |top: u8, alpha: u8, under: u8| (top as f32 + under as f32 * (1.0 - alpha as f32 / 255.0)).round() as i32;
        let mixed = [over(hatch.r(), hatch.a(), palette.bg.r()), over(hatch.g(), hatch.a(), palette.bg.g()), over(hatch.b(), hatch.a(), palette.bg.b())];
        for (got, want) in mixed.into_iter().zip([0x31, 0x3c, 0x4e]) {
            assert!((got - want).abs() <= 2, "{mixed:?}");
        }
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
