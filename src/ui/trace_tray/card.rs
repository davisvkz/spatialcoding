//! A construct's card in the tray: its name and kind over its source, with
//! the line of a call site marked.

use std::ops::RangeInclusive;
use std::path::Path;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};

use crate::highlight::syntect_hl::Highlighter;
use crate::model::{Access, ConstructKind};
use crate::ui::icons;
use crate::ui::theme::Theme;

const HEADER: f32 = 24.0;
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
    pub body: Body,
    /// Drawn as the one the tray is about.
    pub emphasized: bool,
}

impl Card<'_> {
    /// The source lines the card draws, in order, with whether each is the
    /// marked one; `None` stands for the "more lines" row.
    fn rows(&self) -> Vec<Row> {
        let (first, last) = (*self.lines.start(), *self.lines.end());
        let mut out = Vec::new();
        let marked = self.marked.filter(|line| (first..=last).contains(line));
        match self.body {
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
                if self.body == Body::Signature {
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

fn glyph(kind: ConstructKind) -> &'static str {
    icons::construct_icon(kind).unwrap_or(icons::FILE)
}

fn access_label(access: Access) -> &'static str {
    match access {
        Access::Public => "pub",
        Access::CratePublic => "pub(crate)",
        Access::Private | Access::Unknown => "",
    }
}

/// Draws the card at the width left in `ui`.
pub fn draw(ui: &mut egui::Ui, theme: &Theme, highlighter: &mut Highlighter, card: &Card) -> egui::Response {
    let rows = card.rows();
    let height = HEADER + rows.len() as f32 * ROW + 6.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let label = format!("Card {}", card.name);
    response.widget_info(move || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label.clone()));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    let stroke = if card.emphasized { Stroke::new(1.5_f32, theme.accent) } else { Stroke::new(1.0_f32, theme.node_border) };
    painter.rect(rect, 6.0, theme.node_bg, stroke, egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_size(rect.min + Vec2::splat(1.0), Vec2::new(rect.width() - 2.0, HEADER - 1.0)), 5.0, theme.node_header);

    // Header: icon, name, kind and access.
    let mid = rect.top() + HEADER / 2.0;
    painter.text(Pos2::new(rect.left() + 8.0, mid), egui::Align2::LEFT_CENTER, glyph(card.kind), FontId::new(13.0, egui::FontFamily::Name(icons::ICON_FAMILY.into())), theme.text_secondary);
    let name_end = painter
        .text(Pos2::new(rect.left() + 28.0, mid), egui::Align2::LEFT_CENTER, &card.name, FontId::proportional(12.5), theme.text_primary)
        .right();
    let kind = match access_label(card.access) {
        "" => card.kind.label().to_owned(),
        access => format!("{access} {}", card.kind.label()),
    };
    painter.text(Pos2::new(name_end + 8.0, mid), egui::Align2::LEFT_CENTER, kind, FontId::proportional(11.0), theme.text_muted);

    if rows.is_empty() {
        return response;
    }
    let lines = highlighter.highlight_file(card.path, card.content);
    for (at, row) in rows.iter().enumerate() {
        let top = rect.top() + HEADER + at as f32 * ROW;
        let row_rect = Rect::from_min_size(Pos2::new(rect.left() + 1.0, top), Vec2::new(rect.width() - 2.0, ROW));
        match row {
            Row::More(count) => {
                painter.text(
                    Pos2::new(rect.left() + GUTTER + 6.0, top + ROW / 2.0),
                    egui::Align2::LEFT_CENTER,
                    format!("\u{2026} {count} more {}", if *count == 1 { "line" } else { "lines" }),
                    FontId::proportional(11.0),
                    theme.text_muted,
                );
            }
            Row::Line(line) => {
                if card.marked == Some(*line) {
                    painter.rect_filled(row_rect, 0.0, theme.accent.gamma_multiply(0.28));
                    // Where the ribbon of the call site leaves from.
                    super::ribbon::remember(ui, super::ribbon::MARKED_LINE, row_rect);
                }
                painter.text(
                    Pos2::new(rect.left() + GUTTER, top + ROW / 2.0),
                    egui::Align2::RIGHT_CENTER,
                    (line + 1).to_string(),
                    FontId::monospace(FONT * 0.9),
                    theme.line_number,
                );
                if let Some(spans) = lines.get(*line) {
                    let clipped = painter.with_clip_rect(row_rect.shrink2(Vec2::new(2.0, 0.0)));
                    let galley = clipped.layout_job(line_job(spans, theme.text_primary));
                    clipped.galley(Pos2::new(rect.left() + GUTTER + 8.0, top + (ROW - galley.size().y) / 2.0), galley, Color32::WHITE);
                }
            }
        }
    }
    response
}

/// One source line as a layout job, without its line break.
fn line_job(spans: &[(syntect::highlighting::Style, String)], fallback: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_rows = 1;
    job.wrap.max_width = f32::INFINITY;
    for (style, text) in spans {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            continue;
        }
        let color = Highlighter::style_to_egui_color(style);
        job.append(text, 0.0, TextFormat { font_id: FontId::monospace(FONT), color: if color.a() == 0 { fallback } else { color }, ..Default::default() });
    }
    job
}
