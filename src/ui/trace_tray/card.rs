//! A construct's card in the tray: its name and kind over its source, with
//! the lines of the call sites marked in the color of their ribbons.

use std::ops::RangeInclusive;
use std::path::Path;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use super::ribbon::{self, Emphasis};
use crate::canvas::card_style::{self, HeaderLabel};
use crate::canvas::scope_palette::scope_palette;
use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Access, ConstructKind, Hue};
use crate::ui::icons;
use crate::ui::theme::Theme;
use crate::ui::tokens::{Callout, FOCUS_RING_GAP, FOCUS_RING_WIDTH, tokens};

/// The title of a card: one line, as the design's sticky scope header.
pub const HEADER: f32 = 24.0;
/// Width of the stripe along the left edge, as on the canvas at Code.
const STRIPE: f32 = 4.0;
const ROW: f32 = 16.0;
const FONT: f32 = 12.0;
/// The room before the code: the tray's cards have no line numbers.
const CODE_PAD: f32 = 8.0;
/// The button that folds the card, before its icon.
const FOLD: f32 = 16.0;
/// The most source rows a card shows; the rest is "N more lines".
const MAX_ROWS: usize = 16;
/// A card of this many lines or fewer shows its code with Signatures Auto.
const SHORT: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body {
    /// All the code (up to `MAX_ROWS`).
    Full,
    /// The line(s) that declare it.
    Signature,
    /// Only the header.
    Folded,
}

impl Body {
    /// The next of the three, for the chevron of a card: all the code, the
    /// signature, only the title.
    pub fn next(self) -> Self {
        match self {
            Self::Full => Self::Signature,
            Self::Signature => Self::Folded,
            Self::Folded => Self::Full,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Full => "its code",
            Self::Signature => "its signature",
            Self::Folded => "only its title",
        }
    }

    /// What Signatures says for a card of `lines` lines.
    pub fn for_signatures(signatures: crate::trace::Signatures, lines: usize) -> Self {
        use crate::trace::Signatures::{Auto, Off, On};
        match signatures {
            On => Self::Signature,
            Off => Self::Full,
            Auto if lines <= SHORT => Self::Full,
            Auto => Self::Signature,
        }
    }
}

/// A call site in a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    /// The link it is a place of (see [`ribbon::Group`]) and which place.
    pub group: usize,
    pub place: usize,
    /// Its line, 0-based.
    pub line: usize,
    /// The bytes of the name there, counted from the start of the line,
    /// when they are known.
    pub name: Option<(usize, usize)>,
    /// How its row and its ribbon are drawn.
    pub emphasis: Emphasis,
    /// Whether it is the place being read, and the look of its callout.
    pub current: bool,
    pub callout: Callout,
    /// Whether a click on its callout reads it (the places the gutter
    /// steps through).
    pub pick: bool,
}

pub struct Card<'a> {
    pub name: String,
    pub kind: ConstructKind,
    pub access: Access,
    pub path: &'a Path,
    pub content: &'a str,
    /// Lines of the construct, 0-based.
    pub lines: RangeInclusive<usize>,
    /// The lines that declare it.
    pub signature: RangeInclusive<usize>,
    /// The call sites in the card, the current ones among them.
    pub sites: Vec<Site>,
    pub body: Body,
    /// Drawn as the one the tray is about: in the focus ring.
    pub emphasized: bool,
    /// The color family of the construct, as on the canvas.
    pub hue: Option<Hue>,
    /// The construct's key: what the card's own fold is remembered by.
    pub key: &'a str,
    /// What is said after the kind in the title (`4 calls`).
    pub note: Option<String>,
}

/// What drawing a card gave back: the card itself, and the call site whose
/// callout was clicked (its group and place).
pub struct Drawn {
    pub response: egui::Response,
    pub picked: Option<(usize, usize)>,
}

/// Where the user's fold of one card is kept: it lasts while the app runs.
fn fold_id(key: &str) -> egui::Id {
    egui::Id::new(("trace-card-fold", key))
}

impl Card<'_> {
    /// The lines of the places being read: they are shown whatever the fold.
    fn marked(&self) -> Vec<usize> {
        let (first, last) = (*self.lines.start(), *self.lines.end());
        let mut lines: Vec<usize> = self.sites.iter().filter(|site| site.current && (first..=last).contains(&site.line)).map(|site| site.line).collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// The source lines the card draws, in order; `More` stands for the
    /// lines left out.
    fn rows(&self, body: Body) -> Vec<Row> {
        let (first, last) = (*self.lines.start(), *self.lines.end());
        let mut out = Vec::new();
        let marked = self.marked();
        match body {
            Body::Full => {
                let total = last + 1 - first;
                let shown = total.min(MAX_ROWS);
                out.extend((first..first + shown).map(Row::Line));
                // A marked line past the cut is still shown.
                let past: Vec<usize> = marked.into_iter().filter(|line| *line >= first + shown).collect();
                if total > shown + past.len() {
                    out.push(Row::More(total - shown - past.len()));
                }
                out.extend(past.into_iter().map(Row::Line));
            }
            Body::Signature | Body::Folded => {
                if body == Body::Signature {
                    let end = (*self.signature.end()).min(*self.signature.start() + MAX_ROWS - 1);
                    out.extend((*self.signature.start()..=end).map(Row::Line));
                }
                for line in marked {
                    if !out.iter().any(|row| matches!(row, Row::Line(l) if *l == line)) {
                        out.push(Row::Line(line));
                    }
                }
            }
        }
        out
    }
}

enum Row {
    Line(usize),
    More(usize),
}

fn access_badge(access: Access) -> Option<&'static str> {
    match access {
        Access::Public => Some("PUBLIC"),
        Access::CratePublic => Some("CRATE PUBLIC"),
        Access::Private | Access::Unknown => None,
    }
}

/// The ring and the halo around the card the tray is about: the design's
/// focus ring (2 px, 2 px away) over a soft glow of the same color.
pub fn paint_trace_ring(painter: &egui::Painter, rect: Rect) {
    painter.add(trace_halo(rect));
    paint_trace_outline(painter, rect);
}

/// The glow of [`paint_trace_ring`]: painted under the card.
pub fn trace_halo(rect: Rect) -> egui::Shape {
    let halo = egui::epaint::Shadow { offset: [0, 0], blur: 14, spread: 2, color: crate::ui::tokens::css_alpha(tokens().info, 102) };
    halo.as_shape(rect, 4.0).into()
}

/// The ring of [`paint_trace_ring`], outside the card.
pub fn paint_trace_outline(painter: &egui::Painter, rect: Rect) {
    painter.rect_stroke(rect.expand(FOCUS_RING_GAP), 5.0, Stroke::new(FOCUS_RING_WIDTH, tokens().focus), egui::StrokeKind::Outside);
}

/// Draws the card at the width left in `ui`: the same card as on the canvas,
/// in the colors of its kind, with its title over a darker well of code.
pub fn draw(ui: &mut egui::Ui, theme: &Theme, highlighter: &mut Highlighter, card: &Card) -> Drawn {
    // The fold the user chose for this card, over what the options say.
    let chosen = ui.data(|data| data.get_temp::<Body>(fold_id(card.key)));
    let card_body = chosen.unwrap_or(card.body);
    let rows = card.rows(card_body);
    let height = HEADER + rows.len() as f32 * ROW + if rows.is_empty() { 0.0 } else { 8.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let label = format!("Card {}", card.name);
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
    let mut drawn = Drawn { response, picked: None };
    if !ui.is_rect_visible(rect.expand(8.0)) {
        return drawn;
    }
    let palette = scope_palette(card.hue.unwrap_or(Hue::File));
    if card.emphasized {
        // Outside the card: in the column's own clip, not the card's.
        paint_trace_ring(ui.painter(), rect);
    }
    let painter = ui.painter_at(rect);
    painter.rect(rect, 4.0, palette.bg, Stroke::new(1.0_f32, palette.border), egui::StrokeKind::Inside);
    let stripe = if matches!(card.kind, ConstructKind::Field | ConstructKind::Variant) { STRIPE + 2.0 } else { STRIPE };
    let sides = card_style::StripeSides::of(card.kind);
    let (stripe_left, stripe_right) = sides.insets(stripe);
    // As on the canvas: a constructor is hatched over its whole card.
    if card_style::constructor_named(card.kind, &card.name) {
        card_style::paint_hatch(&painter, rect.shrink(1.0), 1.0, card_style::hatch_color(palette));
    }
    card_style::paint_stripe(&painter, rect.shrink(1.0), stripe, sides, palette.border);

    // The chevrons fold this card alone: its code, its signature, its title.
    let chevron = Rect::from_min_size(Pos2::new(rect.left() + stripe_left + 2.0, rect.top()), Vec2::new(FOLD, HEADER));
    let fold = ui.interact(chevron, ui.id().with(("fold", card.key)), Sense::click());
    let next = card_body.next();
    let hint = format!("Fold card {}", card.name);
    fold.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint.clone()));
    painter.text(
        chevron.center(),
        egui::Align2::CENTER_CENTER,
        icons::CHEVRONS_UP_DOWN,
        FontId::new(11.0, egui::FontFamily::Name(icons::ICON_FAMILY.into())),
        if fold.hovered() { tokens().fg1 } else { tokens().fg3 },
    );
    if fold.on_hover_text(format!("Show {}", next.word())).clicked() {
        ui.data_mut(|data| data.insert_temp(fold_id(card.key), next));
    }

    // The title, as on the canvas: icon, name, kind and visibility.
    let header = Rect::from_min_max(Pos2::new(chevron.right() - 4.0, rect.top()), Pos2::new(rect.right() - stripe_right - 2.0, rect.top() + HEADER));
    let (kind, icon) = card_style::title_of(card.kind, &card.name);
    let title = HeaderLabel {
        icon: Some(icon.unwrap_or(icons::FILE)),
        name: &card.name,
        kind,
        access: access_badge(card.access),
        note: card.note.as_deref(),
        gate: None,
    };
    card_style::paint_header(&painter.with_clip_rect(header), header, 12.0, 1.0, false, title, palette);

    if rows.is_empty() {
        return drawn;
    }
    let well = Rect::from_min_max(Pos2::new(rect.left() + stripe_left + 3.0, rect.top() + HEADER), Pos2::new(rect.right() - stripe_right - 4.0, rect.bottom() - 4.0));
    painter.rect_filled(well, 2.0, palette.well);
    let lines = highlighter.highlight_file(card.path, card.content);
    for (at, row) in rows.iter().enumerate() {
        let top = rect.top() + HEADER + 2.0 + at as f32 * ROW;
        let row_rect = Rect::from_min_size(Pos2::new(well.left(), top), Vec2::new(well.width(), ROW));
        let text_left = well.left() + CODE_PAD;
        let line = match row {
            Row::More(count) => {
                painter.text(
                    Pos2::new(text_left, top + ROW / 2.0),
                    egui::Align2::LEFT_CENTER,
                    format!("\u{2026} {count} more {}", if *count == 1 { "line" } else { "lines" }),
                    FontId::proportional(11.0),
                    theme.text_muted,
                );
                continue;
            }
            Row::Line(line) => *line,
        };
        // The row of a call site is washed and edged in the color of its
        // ribbon; the strongest of the row's sites says which.
        let here: Vec<&Site> = card.sites.iter().filter(|site| site.line == line).collect();
        if let Some(emphasis) = here.iter().map(|site| site.emphasis).max() {
            painter.rect_filled(row_rect, 0.0, emphasis.wash());
            painter.rect_stroke(row_rect, 0.0, Stroke::new(1.0_f32, emphasis.edge()), egui::StrokeKind::Inside);
        }
        // Where the ribbon of each call site leaves from.
        for site in &here {
            ribbon::remember_line(ui, site.group, site.place, row_rect);
        }
        let Some(spans) = lines.get(line) else { continue };
        let clipped = painter.with_clip_rect(row_rect.shrink2(Vec2::new(2.0, 0.0)));
        // The boxes of the callouts go under the text, which is laid out
        // first to know where its names are.
        let under_text = clipped.add(egui::Shape::Noop);
        let mut boxes = Vec::new();
        let galley = clipped.layout_job(line_job(spans, theme.text_primary));
        clipped.galley(Pos2::new(text_left, top + (ROW - galley.size().y) / 2.0), galley, Color32::WHITE);
        // The callouts: a box over the name at each call site of the line,
        // the current one in its own look, and the used name underlined.
        let text: String = spans.iter().map(|(_, text)| text.as_str()).collect();
        let width = |part: &str| clipped.layout_no_wrap(part.to_owned(), FontId::monospace(FONT), Color32::PLACEHOLDER).size().x;
        let boxed = |(start, end): (usize, usize)| {
            let left = text_left + width(text.get(..start)?);
            let name = width(text.get(start..end)?);
            (name > 0.0).then(|| Rect::from_min_max(Pos2::new(left - 2.0, top + 1.0), Pos2::new(left + name + 2.0, top + ROW - 1.0)))
        };
        // The current site last, so its box is over the others'.
        let mut ordered = here.clone();
        ordered.sort_by_key(|site| site.current);
        for site in ordered {
            let Some(name) = site.name.and_then(boxed) else { continue };
            let look = if site.current { site.callout } else { Callout::Member };
            let hit = site.pick.then(|| ui.interact(name, ui.id().with(("callout", card.key, site.group, site.place)), Sense::click()));
            let hovered = hit.as_ref().is_some_and(|hit| hit.hovered());
            let (fill, stroke) = if hovered { look.hover_colors() } else { look.colors() };
            boxes.push(egui::Shape::Rect(egui::epaint::RectShape::new(name, 2.0, fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside)));
            // The used name, underlined in the color of its ribbon.
            let under = name.bottom() - 1.0;
            clipped.line_segment([Pos2::new(name.left() + 2.0, under), Pos2::new(name.right() - 2.0, under)], Stroke::new(2.0_f32, site.emphasis.edge()));
            if site.current {
                // Where the beam to the ribbon starts.
                ribbon::remember_callout(ui, site.group, name, look);
            }
            if let Some(hit) = hit {
                let place = site.place + 1;
                hit.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Read call site {place}")));
                if hit.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    drawn.picked = Some((site.group, site.place));
                }
            }
        }
        clipped.set(under_text, egui::Shape::Vec(boxes));
    }
    drawn
}

/// One source line as a layout job, without its line break.
fn line_job(spans: &[(crate::highlight::palette::Paint, String)], fallback: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_rows = 1;
    job.wrap.max_width = f32::INFINITY;
    for (style, text) in spans {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            continue;
        }
        // The tray is chrome: its code keeps the design's palette in every canvas mode.
        let color = crate::highlight::palette::SyntaxPalette::Etchpad.color(*style);
        job.append(text, 0.0, TextFormat { font_id: FontId::monospace(FONT), color: if color.a() == 0 { fallback } else { color }, ..Default::default() });
    }
    job
}
