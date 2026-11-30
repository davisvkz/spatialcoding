//! Ghosts: what the two overview levels draw instead of text.
//!
//! At Architecture a folder shows one ghost per file; at Package a file shows
//! one ghost per construct at its top level. A ghost is a plain rectangle that
//! stands for a node too small to read, with the proportions of what it
//! stands for. The functions here only place rectangles; the canvas paints
//! them.

use egui::{Pos2, Rect, vec2};

use crate::model::{Construct, ConstructKind, Hue};

/// Longest file name a ghost shows before it is cut.
pub const LABEL_CHARS: usize = 10;

/// A file's name as its ghost shows it: ten characters, then `…`.
pub fn ghost_label(name: &str) -> String {
    let mut chars = name.chars();
    let head: String = chars.by_ref().take(LABEL_CHARS).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileGhost {
    pub rect: Rect,
    pub label: String,
}

/// One ghost per file, where the file is, clipped to the folder's `card`.
/// Files outside the card or without area give no ghost. Both the files'
/// rectangles and the card are in the same space; the order is by position
/// (top to bottom, then left to right), so the result does not depend on the
/// order the files come in.
pub fn architecture_ghosts<'a>(files: impl IntoIterator<Item = (&'a str, Rect)>, card: Rect) -> Vec<FileGhost> {
    let mut ghosts: Vec<FileGhost> = files
        .into_iter()
        .filter_map(|(name, rect)| {
            let clipped = rect.intersect(card);
            (clipped.is_positive() && clipped.width() > 0.0 && clipped.height() > 0.0)
                .then(|| FileGhost { rect: clipped, label: ghost_label(name) })
        })
        .collect();
    ghosts.sort_by(|a, b| {
        (a.rect.top(), a.rect.left(), &a.label)
            .partial_cmp(&(b.rect.top(), b.rect.left(), &b.label))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ghosts
}

/// The ghost of a construct at the top level of a file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstructGhost {
    pub rect: Rect,
    /// `None` for what has no color family of its own (`use`, macros).
    pub hue: Option<Hue>,
    /// A thin strip for a line that is not a scope: an import, a constant.
    pub strip: bool,
    /// Which of the constructs given it stands for.
    pub index: usize,
}

/// One ghost per construct directly inside a file, stacked inside `area` in
/// proportion to the lines each covers out of `total_lines`. A scope keeps at
/// least `min_height`, a strip at least `min_strip`; the rows of a container
/// (`{header}`, `{footer}`) never appear since they are not at the top.
pub fn construct_ghosts(
    top_level: &[&Construct],
    area: Rect,
    total_lines: usize,
    min_height: f32,
    min_strip: f32,
) -> Vec<ConstructGhost> {
    if total_lines == 0 || !area.is_positive() {
        return Vec::new();
    }
    let per_line = area.height() / total_lines as f32;
    top_level
        .iter()
        .enumerate()
        .filter(|(_, construct)| !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer))
        .map(|(index, construct)| {
            let strip = construct.hue.is_none();
            let top = area.top() + construct.lines.start as f32 * per_line;
            let lines = (construct.lines.end + 1).saturating_sub(construct.lines.start).max(1);
            let height = (lines as f32 * per_line).max(if strip { min_strip } else { min_height });
            let width = if strip { area.width() * 0.6 } else { area.width() };
            let rect = Rect::from_min_size(Pos2::new(area.left(), top), vec2(width, height))
                .intersect(area);
            ConstructGhost { rect, hue: construct.hue, strip, index }
        })
        .filter(|ghost| ghost.rect.height() > 0.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::analysis::scopes::extract;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), vec2(w, h))
    }

    #[test]
    fn a_long_name_is_cut_at_ten_characters() {
        assert_eq!(ghost_label("lib.rs"), "lib.rs");
        assert_eq!(ghost_label("exactly_10"), "exactly_10");
        assert_eq!(ghost_label("RELEASE-CHANGELOG.md"), "RELEASE-CH…");
        assert_eq!(ghost_label("ação_longa_demais.rs"), "ação_longa…");
    }

    #[test]
    fn a_folder_shows_a_ghost_per_file_clipped_to_its_card_in_reading_order() {
        let card = rect(0.0, 0.0, 100.0, 100.0);
        let files = [
            ("b.rs", rect(50.0, 10.0, 30.0, 20.0)),
            ("a.rs", rect(10.0, 10.0, 30.0, 20.0)),
            ("wide.rs", rect(80.0, 60.0, 60.0, 20.0)),
            ("outside.rs", rect(200.0, 0.0, 10.0, 10.0)),
            ("flat.rs", rect(10.0, 90.0, 10.0, 0.0)),
        ];
        let ghosts = architecture_ghosts(files, card);
        assert_eq!(
            ghosts.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
            ["a.rs", "b.rs", "wide.rs"]
        );
        assert_eq!(ghosts[2].rect, rect(80.0, 60.0, 20.0, 20.0), "clipped to the card");
        let mut reversed = files;
        reversed.reverse();
        assert_eq!(architecture_ghosts(reversed, card), ghosts, "the input order does not matter");
    }

    fn top_level(source: &str) -> (Vec<Construct>, usize) {
        (extract(Path::new("lib.rs"), source), source.lines().count())
    }

    #[test]
    fn a_file_shows_a_ghost_per_top_level_construct_in_proportion_to_its_lines() {
        let source = "use a::b;\nuse c::d;\n\npub struct S {\n    x: u8,\n    y: u8,\n}\n\nimpl S {\n    fn f(&self) {}\n    fn g(&self) {}\n}\n";
        let (all, lines) = top_level(source);
        let file = &all[0];
        let top: Vec<&Construct> = file.children.iter().filter_map(|k| all.iter().find(|c| &c.key == k)).collect();
        let area = rect(10.0, 20.0, 80.0, 120.0);
        let ghosts = construct_ghosts(&top, area, lines, 2.0, 1.0);
        // two imports, the struct, the impl
        assert_eq!(ghosts.len(), 4);
        assert!(ghosts[0].strip && ghosts[1].strip && !ghosts[2].strip && !ghosts[3].strip);
        assert_eq!(ghosts[2].hue, Some(Hue::Type));
        assert_eq!(ghosts[3].hue, Some(Hue::Impl));
        let per_line = 120.0 / lines as f32;
        // the struct covers lines 3..=6 (0-based)
        assert!((ghosts[2].rect.top() - (20.0 + 3.0 * per_line)).abs() < 1e-3);
        assert!((ghosts[2].rect.height() - 4.0 * per_line).abs() < 1e-3);
        assert_eq!(ghosts[2].rect.width(), 80.0);
        assert!(ghosts[0].rect.width() < 80.0, "a strip is narrower than a scope");
        for ghost in &ghosts {
            assert!(area.contains_rect(ghost.rect), "{ghost:?} inside {area:?}");
        }
        assert!(ghosts.windows(2).all(|w| w[0].rect.top() <= w[1].rect.top()), "in source order");
    }

    #[test]
    fn a_tiny_construct_keeps_a_minimum_size_and_an_empty_file_has_no_ghosts() {
        let (all, lines) = top_level("fn a() {}\nfn b() {}\nstruct Unit;\n");
        let file = &all[0];
        let top: Vec<&Construct> = file.children.iter().filter_map(|k| all.iter().find(|c| &c.key == k)).collect();
        let area = rect(0.0, 0.0, 50.0, 3.0);
        let ghosts = construct_ghosts(&top, area, lines, 1.5, 0.5);
        assert!(ghosts.iter().all(|g| g.rect.height() >= 0.5), "{ghosts:?}");
        assert!(ghosts.iter().filter(|g| !g.strip).all(|g| g.rect.height() >= 1.5 || g.rect.bottom() == area.bottom()));
        assert!(construct_ghosts(&top, area, 0, 1.0, 1.0).is_empty());
        assert!(construct_ghosts(&[], area, 3, 1.0, 1.0).is_empty());
    }
}
