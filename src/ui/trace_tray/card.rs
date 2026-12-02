//! A construct's card in the tray: its name and kind over its source, with
//! the line of a call site marked.

use std::ops::RangeInclusive;
use std::path::Path;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use crate::canvas::card_style::{self, HeaderLabel};
use crate::canvas::scope_palette::scope_palette;
use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Access, ConstructKind, Hue};
use crate::ui::icons;
use crate::ui::theme::Theme;
use crate::ui::tokens::{Callout, tokens, with_alpha};

const HEADER: f32 = 34.0;
/// Width of the stripe along the left edge, as on the canvas at Code.
const STRIPE: f32 = 4.0;
const ROW: f32 = 16.0;
const FONT: f32 = 12.0;
const GUTTER: f32 = 34.0;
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
    /// A line to mark (a call site), 0-based.
    pub marked: Option<usize>,
    /// The bytes of the name the marked line's call site is at, counted from
    /// the start of the line, and the look of its callout.
    pub callout: Option<((usize, usize), Callout)>,
    /// The call sites in the card: which place each is, its line and the
    /// bytes of the name there, counted from the start of the line.
    pub sites: Vec<Site>,
    pub body: Body,
    /// Drawn as the one the tray is about.
    pub emphasized: bool,
    /// The color family of the construct, as on the canvas.
    pub hue: Option<Hue>,
    /// The construct's key: what the card's own fold is remembered by.
    pub key: &'a str,
}

/// A call site in a card: which place it is, its line, and the bytes of
/// the name there counted from the start of the line, when they are known.
pub type Site = (usize, usize, Option<(usize, usize)>);

/// Where the user's fold of one card is kept: it lasts while the app runs.
fn fold_id(key: &str) -> egui::Id {
    egui::Id::new(("trace-card-fold", key))
}

impl Card<'_> {
    /// The source lines the card draws, in order, with whether each is the
    /// marked one; `None` stands for the "more lines" row.
    fn rows(&self, body: Body) -> Vec<Row> {
        let (first, last) = (*self.lines.start(), *self.lines.end());
        let mut out = Vec::new();
        let marked = self.marked.filter(|line| (first..=last).contains(line));
        match body {
            Body::Full => {
                let total = last + 1 - first;
                let shown = total.min(MAX_ROWS);
                out.extend((first..first + shown).map(Row::Line));
                // A marked line past the cut is still shown.
                if let Some(line) = marked.filter(|line| *line >= first + shown) {
                    out.push(Row::More(total - shown - 1));
                    out.push(Row::Line(line));
                } else if total > shown {
                    out.push(Row::More(total - shown));
                }
            }
            Body::Signature | Body::Folded => {
                if body == Body::Signature {
                    let end = (*self.signature.end()).min(*self.signature.start() + MAX_ROWS - 1);
                    out.extend((*self.signature.start()..=end).map(Row::Line));
                }
                if let Some(line) = marked.filter(|line| !out.iter().any(|row| matches!(row, Row::Line(l) if l == line))) {
                    out.push(Row::Line(line));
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

/// Draws the card at the width left in `ui`: the same card as on the canvas,
/// in the colors of its kind, with its title over a darker well of code.
pub fn draw(ui: &mut egui::Ui, theme: &Theme, highlighter: &mut Highlighter, card: &Card) -> egui::Response {
    // The fold the user chose for this card, over what the options say.
    let chosen = ui.data(|data| data.get_temp::<Body>(fold_id(card.key)));
    let card_body = chosen.unwrap_or(card.body);
    let rows = card.rows(card_body);
    let height = HEADER + rows.len() as f32 * ROW + if rows.is_empty() { 0.0 } else { 8.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let label = format!("Card {}", card.name);
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    let palette = scope_palette(card.hue.unwrap_or(Hue::File));
    let relative = tokens().relative;
    let stroke = if card.emphasized { Stroke::new(1.5_f32, relative) } else { Stroke::new(1.0_f32, palette.border) };
    painter.rect(rect, 4.0, palette.bg, stroke, egui::StrokeKind::Inside);
    let stripe = if matches!(card.kind, ConstructKind::Field | ConstructKind::Variant) { STRIPE + 2.0 } else { STRIPE };
    let sides = card_style::StripeSides::of(card.kind);
    let (stripe_left, stripe_right) = sides.insets(stripe);
    // As on the canvas: a constructor is hatched over its whole card.
    if card_style::constructor_named(card.kind, &card.name) {
        card_style::paint_hatch(&painter, rect.shrink(1.0), 1.0, card_style::hatch_color(palette));
    }
    card_style::paint_stripe(&painter, rect.shrink(1.0), stripe, sides, palette.border);

    // The title, as on the canvas: icon, name, kind and visibility.
    let header = Rect::from_min_max(Pos2::new(rect.left() + stripe_left, rect.top()), Pos2::new(rect.right() - 24.0 - stripe_right, rect.top() + HEADER));
    let (kind, icon) = card_style::title_of(card.kind, &card.name);
    let title = HeaderLabel {
        icon: Some(icon.unwrap_or(icons::FILE)),
        name: &card.name,
        kind,
        access: access_badge(card.access),
        note: None,
        gate: None,
    };
    card_style::paint_header(&painter.with_clip_rect(header), header, 12.5, 1.0, false, title, palette);

    // The chevron folds this card alone: its code, its signature, its title.
    let chevron = Rect::from_min_size(Pos2::new(rect.right() - 24.0 - stripe_right, rect.top() + 2.0), Vec2::new(22.0, HEADER - 4.0));
    let fold = ui.interact(chevron, ui.id().with(("fold", card.key)), Sense::click());
    let next = card_body.next();
    let hint = format!("Fold card {}", card.name);
    fold.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, hint.clone()));
    let glyph = if card_body == Body::Folded { icons::CHEVRON_RIGHT } else { icons::CHEVRON_DOWN };
    painter.text(
        chevron.center(),
        egui::Align2::CENTER_CENTER,
        glyph,
        FontId::new(12.0, egui::FontFamily::Name(icons::ICON_FAMILY.into())),
        if fold.hovered() { palette.text } else { palette.color },
    );
    if fold.on_hover_text(format!("Show {}", next.word())).clicked() {
        ui.data_mut(|data| data.insert_temp(fold_id(card.key), next));
    }

    if rows.is_empty() {
        return response;
    }
    let well = Rect::from_min_max(Pos2::new(rect.left() + stripe_left + 3.0, rect.top() + HEADER), Pos2::new(rect.right() - stripe_right - 4.0, rect.bottom() - 4.0));
    painter.rect_filled(well, 2.0, palette.well);
    let lines = highlighter.highlight_file(card.path, card.content);
    for (at, row) in rows.iter().enumerate() {
        let top = rect.top() + HEADER + 2.0 + at as f32 * ROW;
        let row_rect = Rect::from_min_size(Pos2::new(well.left(), top), Vec2::new(well.width(), ROW));
        let text_left = well.left() + GUTTER;
        match row {
            Row::More(count) => {
                painter.text(
                    Pos2::new(text_left + 6.0, top + ROW / 2.0),
                    egui::Align2::LEFT_CENTER,
                    format!("\u{2026} {count} more {}", if *count == 1 { "line" } else { "lines" }),
                    FontId::proportional(11.0),
                    theme.text_muted,
                );
            }
            Row::Line(line) => {
                if card.marked == Some(*line) {
                    // The current call site, in the tray's own color.
                    painter.rect_filled(row_rect, 0.0, with_alpha(relative, 70));
                    painter.rect_filled(Rect::from_min_size(row_rect.min, Vec2::new(2.0, ROW)), 0.0, relative);
                    // Where the ribbon of the call site leaves from.
                    super::ribbon::remember(ui, super::ribbon::MARKED_LINE, row_rect);
                } else if card.sites.iter().any(|(_, site, _)| site == line) {
                    painter.rect_filled(row_rect, 0.0, with_alpha(relative, 26));
                }
                for (place, _, _) in card.sites.iter().filter(|(_, site, _)| site == line) {
                    super::ribbon::remember_site(ui, *place, row_rect);
                }
                painter.text(
                    Pos2::new(text_left, top + ROW / 2.0),
                    egui::Align2::RIGHT_CENTER,
                    (line + 1).to_string(),
                    FontId::monospace(FONT * 0.9),
                    theme.line_number,
                );
                if let Some(spans) = lines.get(*line) {
                    let clipped = painter.with_clip_rect(row_rect.shrink2(Vec2::new(2.0, 0.0)));
                    let galley = clipped.layout_job(line_job(spans, theme.text_primary));
                    clipped.galley(Pos2::new(text_left + 8.0, top + (ROW - galley.size().y) / 2.0), galley, Color32::WHITE);
                    // The callouts: a box over the name at each call site of
                    // the line, the current one in its own look.
                    let text: String = spans.iter().map(|(_, text)| text.as_str()).collect();
                    let width = |part: &str| clipped.layout_no_wrap(part.to_owned(), FontId::monospace(FONT), Color32::PLACEHOLDER).size().x;
                    let boxed = |(start, end): (usize, usize)| {
                        let left = text_left + 8.0 + width(text.get(..start)?);
                        let name = width(text.get(start..end)?);
                        (name > 0.0).then(|| Rect::from_min_max(Pos2::new(left - 2.0, top + 1.0), Pos2::new(left + name + 2.0, top + ROW - 1.0)))
                    };
                    let current = card.callout.filter(|_| card.marked == Some(*line));
                    for (_, _, name) in card.sites.iter().filter(|(_, site, name)| site == line && current.is_none_or(|(at, _)| Some(at) != *name)) {
                        if let Some(rect) = name.and_then(boxed) {
                            let (fill, stroke) = Callout::Member.colors();
                            clipped.rect(rect, 2.0, fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
                        }
                    }
                    if let Some((name, look)) = current
                        && let Some(rect) = boxed(name)
                    {
                        let (fill, stroke) = look.colors();
                        clipped.rect(rect, 2.0, fill, Stroke::new(1.0_f32, stroke), egui::StrokeKind::Inside);
                        // Where the beam to the ribbon starts.
                        super::ribbon::remember(ui, super::ribbon::CALLOUT, rect);
                        ui.data_mut(|data| data.insert_temp(egui::Id::new(super::ribbon::CALLOUT_LOOK), look));
                    }
                }
            }
        }
    }
    response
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
