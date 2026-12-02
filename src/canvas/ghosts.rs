//! Ghosts: what the two overview levels draw instead of text.
//!
//! At Architecture a folder shows one ghost per file; at Package a file shows
//! a ghost for each of its Module cards, two levels deep, with no text. A ghost is a plain rectangle that
//! stands for a node too small to read, with the proportions of what it
//! stands for. The functions here only place rectangles; the canvas paints
//! them.

use egui::{Pos2, Rect, vec2};

use crate::model::Hue;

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

/// The height of a file's ghost at Architecture, in world units: enough for
/// its name at the zoom the level is shown at.
pub const FILE_GHOST_HEIGHT: f32 = 160.0;

/// One ghost per file, at the top of the file and as wide as it, clipped to
/// the folder's `card`. Every ghost is `height` tall, so files read as a row
/// of equal tiles whatever their length; a file shorter than that keeps its
/// own height, so its ghost never reaches the file under it. Files outside
/// the card or without area give no ghost. The files' rectangles, the card
/// and the height are in the same space; the order is by position (top to
/// bottom, then left to right), so the result does not depend on the order
/// the files come in.
pub fn architecture_ghosts<'a>(files: impl IntoIterator<Item = (&'a str, Rect)>, card: Rect, height: f32) -> Vec<FileGhost> {
    let mut ghosts: Vec<FileGhost> = files
        .into_iter()
        .filter_map(|(name, rect)| {
            let tile = Rect::from_min_size(rect.min, vec2(rect.width(), rect.height().min(height)));
            let clipped = tile.intersect(card);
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

/// A card of a file as the Module level lays it out: what a ghost of the
/// Package level stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardShape {
    /// Across, fractions of the file's width; down, rows of the file's body.
    pub rect: Rect,
    /// `None` for what has no title: a const, a static.
    pub hue: Option<Hue>,
    /// How many cards it is inside: 0 at the top of the file.
    pub depth: usize,
}

/// The ghost of a construct in a file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConstructGhost {
    pub rect: Rect,
    /// `None` for what has no color family of its own (`use`, macros, a const).
    pub hue: Option<Hue>,
    /// A thin strip for lines that are in no card: imports, a constant.
    pub strip: bool,
    /// 0 at the top of the file, 1 inside a ghost.
    pub depth: usize,
}

/// The deepest card that gets a ghost: a method inside its impl.
pub const GHOST_DEPTH: usize = 1;
/// Narrowest and shortest a ghost is drawn, in pixels.
pub const MIN_GHOST: f32 = 2.0;
/// The height of a strip, in pixels: least and most.
pub const STRIP_HEIGHT: std::ops::RangeInclusive<f32> = 1.0..=2.0;
/// How much of its well a strip spans.
const STRIP_WIDTH: f32 = 0.35;

/// The ghosts of a file at Package: its Module cards, as far as
/// `GHOST_DEPTH`, drawn where they are in the file, with `rows` rows of the
/// body mapped onto `area`. A card smaller than `MIN_GHOST` on a side gives
/// no ghost, nor does a card inside one that gave none. Each of `wells`,
/// the lines of the file that are in no card, gives a strip, and so does a
/// card with no hue. The strips come first, then the cards in the order
/// given, which has a card before the cards inside it.
pub fn package_ghosts(cards: &[CardShape], wells: &[Rect], rows: f32, area: Rect) -> Vec<ConstructGhost> {
    if rows <= 0.0 || !area.is_positive() {
        return Vec::new();
    }
    let per_row = area.height() / rows;
    let project = |rect: Rect| {
        Rect::from_min_max(
            Pos2::new(area.left() + rect.left() * area.width(), area.top() + rect.top() * per_row),
            Pos2::new(area.left() + rect.right() * area.width(), area.top() + rect.bottom() * per_row),
        )
    };
    let strip = |rect: Rect, depth: usize| {
        let rect = project(rect);
        let height = rect.height().clamp(*STRIP_HEIGHT.start(), *STRIP_HEIGHT.end());
        let rect = Rect::from_min_size(rect.min, vec2(rect.width() * STRIP_WIDTH, height)).intersect(area);
        (rect.width() >= MIN_GHOST && rect.height() > 0.0).then_some(ConstructGhost { rect, hue: None, strip: true, depth })
    };
    let mut ghosts: Vec<ConstructGhost> = wells.iter().filter(|well| well.is_positive()).filter_map(|well| strip(*well, 0)).collect();
    // The depth under which cards are skipped because the one they are in was.
    let mut skipped: Option<usize> = None;
    for card in cards {
        if skipped.is_some_and(|depth| card.depth > depth) {
            continue;
        }
        skipped = None;
        if card.depth > GHOST_DEPTH || !card.rect.is_positive() {
            continue;
        }
        if card.hue.is_none() {
            ghosts.extend(strip(card.rect, card.depth));
            continue;
        }
        let rect = project(card.rect).intersect(area);
        if rect.width() < MIN_GHOST || rect.height() < MIN_GHOST {
            skipped = Some(card.depth);
            continue;
        }
        ghosts.push(ConstructGhost { rect, hue: card.hue, strip: false, depth: card.depth });
    }
    ghosts
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let ghosts = architecture_ghosts(files, card, 1000.0);
        assert_eq!(
            ghosts.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
            ["a.rs", "b.rs", "wide.rs"]
        );
        assert_eq!(ghosts[2].rect, rect(80.0, 60.0, 20.0, 20.0), "clipped to the card");
        let mut reversed = files;
        reversed.reverse();
        assert_eq!(architecture_ghosts(reversed, card, 1000.0), ghosts, "the input order does not matter");
    }

    #[test]
    fn file_ghosts_have_one_height_at_the_top_of_their_files() {
        let card = rect(0.0, 0.0, 2000.0, 5000.0);
        // A long file, a medium one beside it and a file shorter than a ghost under it.
        let files = [
            ("long.rs", rect(100.0, 100.0, 700.0, 4000.0)),
            ("medium.rs", rect(900.0, 100.0, 700.0, 600.0)),
            ("tiny.rs", rect(900.0, 800.0, 700.0, 90.0)),
        ];
        let ghosts = architecture_ghosts(files, card, FILE_GHOST_HEIGHT);
        let of = |name: &str| ghosts.iter().find(|ghost| ghost.label == ghost_label(name)).unwrap().rect;
        assert_eq!(of("long.rs"), rect(100.0, 100.0, 700.0, FILE_GHOST_HEIGHT));
        assert_eq!(of("medium.rs"), rect(900.0, 100.0, 700.0, FILE_GHOST_HEIGHT));
        assert_eq!(of("long.rs").height(), of("medium.rs").height(), "a file's length does not show");
        // A file shorter than a ghost keeps its height and stays clear of what is under it.
        assert_eq!(of("tiny.rs"), rect(900.0, 800.0, 700.0, 90.0));
        assert!(ghosts.windows(2).all(|pair| !pair[0].rect.intersects(pair[1].rect)));
    }

    fn card(x: f32, y: f32, w: f32, h: f32, hue: Hue, depth: usize) -> CardShape {
        CardShape { rect: rect(x, y, w, h), hue: Some(hue), depth }
    }

    #[test]
    fn a_ghost_is_its_module_card_in_the_body_of_the_file_two_levels_deep() {
        // An impl over the whole width with two methods side by side and a statement card inside one.
        let cards = [
            card(0.0, 2.0, 1.0, 8.0, Hue::Impl, 0),
            card(0.1, 4.0, 0.3, 4.0, Hue::Method, 1),
            card(0.12, 5.0, 0.1, 1.0, Hue::Method, 2),
            card(0.5, 4.0, 0.3, 2.0, Hue::Method, 1),
        ];
        let area = rect(100.0, 50.0, 200.0, 100.0);
        let ghosts = package_ghosts(&cards, &[], 10.0, area);
        assert_eq!(ghosts.len(), 3, "the card of depth 2 has no ghost: {ghosts:?}");
        assert_eq!(ghosts[0].rect, rect(100.0, 70.0, 200.0, 80.0));
        assert_eq!((ghosts[0].hue, ghosts[0].depth), (Some(Hue::Impl), 0));
        assert_eq!(ghosts[1].rect, rect(120.0, 90.0, 60.0, 40.0));
        assert_eq!(ghosts[2].rect, rect(200.0, 90.0, 60.0, 20.0));
        assert!(ghosts[1..].iter().all(|ghost| ghost.depth == 1 && ghost.hue == Some(Hue::Method) && !ghost.strip));
        // The methods are inside the impl and beside each other, as at Module.
        assert!(ghosts[0].rect.contains_rect(ghosts[1].rect) && ghosts[0].rect.contains_rect(ghosts[2].rect));
        assert!(ghosts[1].rect.right() < ghosts[2].rect.left());
    }

    #[test]
    fn the_lines_in_no_card_are_thin_strips_and_a_const_is_one_too() {
        let wells = [rect(0.0, 0.0, 1.0, 6.0), rect(0.0, 9.0, 1.0, 0.05)];
        let cards = [CardShape { rect: rect(0.0, 7.0, 1.0, 1.0), hue: None, depth: 0 }];
        let area = rect(0.0, 0.0, 100.0, 50.0);
        let ghosts = package_ghosts(&cards, &wells, 10.0, area);
        assert_eq!(ghosts.len(), 3);
        assert!(ghosts.iter().all(|ghost| ghost.strip && ghost.hue.is_none()));
        // Six rows of imports would be 30 px tall: a strip is 2 px at most, and 1 px at least.
        assert_eq!(ghosts[0].rect, rect(0.0, 0.0, 35.0, 2.0));
        assert_eq!(ghosts[1].rect.height(), 1.0);
        assert_eq!(ghosts[2].rect.top(), 35.0);
        assert!(ghosts.iter().all(|ghost| ghost.rect.width() < area.width() * 0.5), "narrower than a card");
    }

    #[test]
    fn nothing_under_two_pixels_is_drawn_nor_what_is_inside_it() {
        let cards = [
            card(0.0, 0.0, 1.0, 1.0, Hue::Impl, 0),
            card(0.1, 0.2, 0.5, 0.5, Hue::Method, 1),
            card(0.0, 2.0, 1.0, 6.0, Hue::Type, 0),
            card(0.1, 3.0, 0.01, 2.0, Hue::Field, 1),
            card(0.3, 3.0, 0.4, 2.0, Hue::Field, 1),
        ];
        // A row is 1.5 px: the impl is too short, and so its method is not drawn either.
        let area = rect(0.0, 0.0, 100.0, 15.0);
        let ghosts = package_ghosts(&cards, &[], 10.0, area);
        assert_eq!(ghosts.iter().map(|ghost| ghost.hue).collect::<Vec<_>>(), [Some(Hue::Type), Some(Hue::Field)]);
        assert!(ghosts.iter().all(|ghost| ghost.rect.width() >= MIN_GHOST && ghost.rect.height() >= MIN_GHOST));
        for ghost in &ghosts {
            assert!(area.contains_rect(ghost.rect), "{ghost:?} inside {area:?}");
        }
        assert!(package_ghosts(&cards, &[], 0.0, area).is_empty());
        assert!(package_ghosts(&cards, &[], 10.0, Rect::NOTHING).is_empty());
        assert!(package_ghosts(&[], &[], 10.0, area).is_empty());
    }
}
