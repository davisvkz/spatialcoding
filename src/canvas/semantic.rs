//! File scope hierarchy and its two projections: a tiled map and source rows.

use std::collections::{HashMap, HashSet};

use egui::{Pos2, Rect};
use tree_sitter::Node;

use crate::analysis::cst::parse_tree;
use crate::analysis::scopes::{
    self, BlockKind, MAX_BLOCKS, MAX_DEPTH, callable_initializer, declaration, is_body, name_node,
    statement_label,
};
use crate::analysis::dependencies::LineSpan;
use crate::edges::edge_store::NameSpan;
use crate::model::{Construct, ConstructKind, Hue};

use super::card_style;
use super::ghosts::CardShape;
use super::scope_palette::{ScopePalette, scope_palette};
use crate::ui::tokens::{LevelGeometry, MIN_SCOPE_WIDTH};
use crate::nodes::file_node::{FileNode, Shape};
use crate::nodes::selection::SelectedSymbol;

/// How the canvas presents the code. The level is chosen on its own (the
/// toolbar, `G` and `Shift+G`, the command) and does not follow the camera
/// zoom: zooming changes how big things are, not what is drawn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CanvasMode {
    Architecture,
    Package,
    Module,
    #[default]
    #[serde(alias = "Classic", alias = "classic")]
    Code,
}

impl CanvasMode {
    pub const LEVELS: [(Self, &str); 4] = [
        (Self::Architecture, "Architecture"),
        (Self::Package, "Package"),
        (Self::Module, "Module"),
        (Self::Code, "Code"),
    ];

    pub fn is_overview(self) -> bool {
        matches!(self, Self::Architecture | Self::Package)
    }

    /// What files are laid out as at this level: their cards at Module and
    /// Code, their source at the others.
    pub fn shape(self) -> Shape {
        if matches!(self, Self::Module | Self::Code) { Shape::Cards } else { Shape::Source }
    }

    /// The zoom a level is shown at when it is chosen.
    pub fn preset_zoom(self) -> Option<f32> {
        Some(match self {
            Self::Architecture => 0.08,
            Self::Package => 0.20,
            Self::Module => 0.65,
            Self::Code => crate::nodes::lod::MAX_ZOOM,
        })
    }

    /// The next level with more detail; `None` at `Code`.
    pub fn more_detail(self) -> Option<Self> {
        match self {
            Self::Architecture => Some(Self::Package),
            Self::Package => Some(Self::Module),
            Self::Module => Some(Self::Code),
            _ => None,
        }
    }

    /// The next level with less detail; `None` at `Architecture`.
    pub fn less_detail(self) -> Option<Self> {
        match self {
            Self::Package => Some(Self::Architecture),
            Self::Module => Some(Self::Package),
            Self::Code => Some(Self::Module),
            _ => None,
        }
    }

    /// The name a command or a query uses for the level.
    pub fn name(self) -> &'static str {
        match self {
            Self::Architecture => "architecture",
            Self::Package => "package",
            Self::Module => "module",
            Self::Code => "code",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Architecture, Self::Package, Self::Module, Self::Code]
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(name))
    }
}

/// The hue of a block the model has no construct for: types are in the type
/// hue, callables in the method one, values with the fields and statements
/// with the variants.
fn block_hue(kind: BlockKind) -> Hue {
    match kind {
        BlockKind::Type => Hue::Type,
        BlockKind::Callable => Hue::Method,
        BlockKind::Value => Hue::Field,
        BlockKind::Statement => Hue::Variant,
    }
}

/// Rows a card's title takes above its code at the Code level.
pub const TITLE_ROWS: f32 = 2.0;
/// Rows left under a card's last well or card, inside its border.
const CARD_PAD_ROWS: f32 = 0.5;
/// Rows of padding above the first and under the last line of a well.
const WELL_PAD_ROWS: f32 = 0.25;
/// Rows between a card and what follows it.
const CARD_GAP_ROWS: f32 = 0.25;
/// World pixels from a card's border to its rows and to the cards inside it.
const CARD_INSET: f32 = 8.0;
/// A label is drawn at this size on the screen or not at all.
pub const MIN_LABEL_PX: f32 = 9.0;

struct Block {
    kind: BlockKind,
    label: &'static str,
    name: String,
    name_span: Option<NameSpan>,
    /// The line of the declaration: what a card is known by.
    start: usize,
    end: usize,
    depth: usize,
    /// The first line of the doc comments and attributes above `start`, or
    /// `start`: where the card begins at the Code level.
    lead: usize,
    /// A `const` or a `static`: a well of code without a title.
    anon: bool,
}

impl Block {
    fn new(
        node: Node<'_>,
        source: &str,
        depth: usize,
        kind: BlockKind,
        label: &'static str,
    ) -> Self {
        let name = name_node(node);
        let name_span = name.and_then(|n| {
            let (start, end) = (n.start_position(), n.end_position());
            (start.row == end.row && start.column < end.column).then_some(NameSpan {
                line: start.row,
                start_byte: start.column,
                end_byte: end.column,
            })
        });
        let name = name
            .and_then(|n| n.utf8_text(source.as_bytes()).ok())
            .map(|text| {
                text.lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(72)
                    .collect()
            })
            .unwrap_or_default();
        let end = node.end_position();
        let start = node.start_position().row;
        Self {
            kind,
            label,
            name,
            name_span,
            start,
            depth,
            lead: start,
            anon: label == "value",
            end: if end.column == 0 {
                end.row.saturating_sub(1).max(start)
            } else {
                end.row
            },
        }
    }
}

struct FileBlocks(Vec<Block>);

fn scope_children(blocks: &[Block], code_lines: usize) -> Vec<Vec<usize>> {
    let mut children = vec![Vec::new(); blocks.len() + 1];
    let root = blocks.len();
    let mut parents = vec![root];
    for (index, block) in blocks.iter().enumerate() {
        // Hidden long-file rows do not produce clickable cards.
        if block.start >= code_lines {
            break;
        }
        parents.truncate(block.depth + 1);
        // A statement is a row of its callable, not a card of its own.
        if block.kind != BlockKind::Statement {
            children[*parents.last().unwrap_or(&root)].push(index);
        }
        parents.push(index);
    }
    children
}

/// Where the cards of a file are at Module and Code, which share it.
/// Horizontal coordinates are fractions of the layout's `width`; vertical
/// coordinates count rows of the file from its first line (cards side by
/// side share rows).
struct CardLayout {
    cards: Vec<Rect>,
    /// One per source line. A blank line of the file or of a container has
    /// no height.
    rows: Vec<Rect>,
    /// The wells of each card and, last, of the file: every run of lines
    /// that are the card's own, between the cards inside it. The first of a
    /// container holds its doc comments, attributes and opening line, the
    /// last its closing line.
    wells: Vec<Vec<Rect>>,
    /// The frame of each group of cards that use one another, under the
    /// column of the cards and lines that use nothing of the file.
    lanes: Vec<Rect>,
    /// World pixels from the file's left edge to its right edge.
    width: f32,
    /// Rows from the first to the end of the last: the lines plus the
    /// titles and the padding of the cards.
    height: f32,
}

/// World pixels from the file's edge to its column and its lanes.
const FILE_INSET: f32 = 6.0;
/// World pixels from a lane's frame to its cards.
const LANE_INSET: f32 = 10.0;
/// Rows from a lane's frame to its cards, above and below.
const LANE_PAD_ROWS: f32 = 0.75;
/// Rows between the column of loose things and a lane, and between lanes.
const LANE_GAP_ROWS: f32 = 1.0;
/// The most characters of one line a card is made wide enough for. A longer
/// line, such as a long string or table, is cut at its card's edge; counting
/// it whole made one card, and its file, many times wider than the rest
/// (fd's `main.rs`: one line of 2,950 characters, 24,000 px).
const MAX_LINE_CHARS: usize = 120;
/// World pixels between two columns of a lane: room for the wires.
const COLUMN_GAP: f32 = 56.0;
/// World pixels a character of a title's name and of its small print take.
const TITLE_ADVANCE: (f32, f32) = (7.0, 5.9);
/// World pixels a character of a file's name takes in its title at Code,
/// where it is largest.
const FILE_TITLE_ADVANCE: f32 = 6.6;

struct Packing<'a> {
    blocks: &'a [Block],
    children: Vec<Vec<usize>>,
    blank: Vec<bool>,
    /// The width each card asks for, in world pixels: its own content or
    /// its widest child, whichever is wider.
    natural: Vec<f32>,
}

impl CardLayout {
    /// The cards of a file laid out as the Etchpad does: the lines of the
    /// file and the cards that use nothing of it and are used by nothing of
    /// it stacked in a column at the top left, in source order; under them,
    /// one framed lane for each group of cards that use one another, the
    /// cards in columns by how far down the uses they are (the user on the
    /// left, what it uses on the right). `calls` are the uses between cards
    /// of the top level, by block index.
    fn flow(blocks: &[Block], calls: &[(usize, usize)], node: &FileNode, char_width: f32) -> Self {
        let n = node.code_lines();
        let lines: Vec<_> = node.content.lines().take(n).collect();
        let children = scope_children(blocks, n);
        // A line counts at most `MAX_LINE_CHARS` toward a card's width; the
        // rest is cut by its row (decision-209).
        let widths: Vec<f32> = (0..n)
            .map(|i| {
                lines.get(i).map_or(0.0, |s| s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>().min(MAX_LINE_CHARS) as f32 * char_width)
            })
            .collect();
        let natural = natural_widths(blocks, &children, &widths);
        let packing = Packing {
            blocks,
            children,
            blank: (0..n).map(|i| lines.get(i).is_none_or(|s| s.trim().is_empty())).collect(),
            natural,
        };
        let mut layout = Self {
            cards: vec![Rect::NOTHING; blocks.len()],
            rows: vec![Rect::NOTHING; n],
            wells: vec![Vec::new(); blocks.len() + 1],
            lanes: Vec::new(),
            width: 0.0,
            height: 0.0,
        };
        let root = blocks.len();
        let top = packing.complete_children(root, 0..n);
        let at: HashMap<usize, usize> = top.iter().enumerate().map(|(position, &(block, _))| (block, position)).collect();
        let mut uses: Vec<(usize, usize)> =
            calls.iter().filter_map(|(from, to)| Some((*at.get(from)?, *at.get(to)?))).filter(|(from, to)| from != to).collect();
        uses.sort_unstable();
        uses.dedup();
        let lanes = lanes_of(top.len(), &uses);
        let in_lane: HashSet<usize> = lanes.iter().flatten().copied().collect();

        // The column of loose things: the file's own lines and the cards in no lane.
        let left = FILE_INSET;
        let mut column = Flow { owner: root, x: left..left, y: 0.0, placed: false, collapse: true };
        let mut right = left + MIN_SCOPE_WIDTH;
        let mut source = 0;
        let place_lines = |layout: &mut Self, column: &mut Flow, range: std::ops::Range<usize>, right: &mut f32| {
            let widest = range.clone().filter(|&line| !packing.blank[line]).map(|line| widths[line]).fold(0.0_f32, f32::max);
            let width = (widest + CARD_INSET * 2.0).max(MIN_SCOPE_WIDTH);
            column.x = left..left + width;
            packing.place_rows(layout, column, range);
            *right = right.max(left + width);
        };
        for (position, &(card, lead)) in top.iter().enumerate() {
            place_lines(&mut layout, &mut column, source..lead, &mut right);
            let end = (blocks[card].end + 1).min(n);
            if !in_lane.contains(&position) {
                if column.placed {
                    column.y += CARD_GAP_ROWS;
                }
                let width = packing.natural[card];
                column.y = packing.place(&mut layout, card, lead..end, left..left + width, column.y);
                column.placed = true;
                right = right.max(left + width);
            }
            source = end;
        }
        place_lines(&mut layout, &mut column, source..n, &mut right);

        // The lanes, under the column.
        let mut y = column.y;
        let mut placed = column.placed;
        for lane in &lanes {
            if placed {
                y += LANE_GAP_ROWS;
            }
            let top_y = y;
            let mut x = left + LANE_INSET;
            let mut bottom = top_y + LANE_PAD_ROWS;
            for cards in columns_of(lane, &uses) {
                let width = cards.iter().map(|&position| packing.natural[top[position].0]).fold(0.0_f32, f32::max);
                let mut y = top_y + LANE_PAD_ROWS;
                for (index, &position) in cards.iter().enumerate() {
                    let (card, lead) = top[position];
                    if index > 0 {
                        y += CARD_GAP_ROWS * 2.0;
                    }
                    let end = (blocks[card].end + 1).min(n);
                    y = packing.place(&mut layout, card, lead..end, x..x + packing.natural[card], y);
                }
                bottom = bottom.max(y);
                x += width + COLUMN_GAP;
            }
            let frame = Rect::from_min_max(Pos2::new(left, top_y), Pos2::new(x - COLUMN_GAP + LANE_INSET, bottom + LANE_PAD_ROWS));
            right = right.max(frame.right());
            layout.lanes.push(frame);
            y = frame.bottom();
            placed = true;
        }

        // Never narrower than the file's title: its icon, its name and the word `file`.
        let title = node.file_name().chars().count() as f32 * FILE_TITLE_ADVANCE + 70.0;
        layout.width = (right + FILE_INSET).max(title);
        layout.height = y;
        // Horizontal coordinates become fractions of the width.
        let width = layout.width;
        let scale = |rect: &mut Rect| {
            if rect.is_finite() {
                rect.min.x /= width;
                rect.max.x /= width;
            }
        };
        layout.cards.iter_mut().chain(layout.rows.iter_mut()).chain(layout.wells.iter_mut().flatten()).chain(layout.lanes.iter_mut()).for_each(scale);
        layout
    }
}

/// The groups of `count` cards that use one another (`uses` between their
/// positions, either way), each in source order, the groups in the order of
/// their first card. A card that uses nothing and is used by nothing is in
/// no group.
fn lanes_of(count: usize, uses: &[(usize, usize)]) -> Vec<Vec<usize>> {
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let mut parent: Vec<usize> = (0..count).collect();
    for &(from, to) in uses {
        let (a, b) = (root(&mut parent, from), root(&mut parent, to));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    let linked: HashSet<usize> = uses.iter().flat_map(|&(from, to)| [from, to]).collect();
    let mut lanes: Vec<Vec<usize>> = Vec::new();
    let mut lane_of: HashMap<usize, usize> = HashMap::new();
    for position in (0..count).filter(|position| linked.contains(position)) {
        let group = root(&mut parent, position);
        let lane = *lane_of.entry(group).or_insert_with(|| {
            lanes.push(Vec::new());
            lanes.len() - 1
        });
        lanes[lane].push(position);
    }
    lanes
}

/// The columns of one lane: a card is one column right of the furthest card
/// that uses it, so what a card uses is on its right. A use that closes a
/// cycle is left out, the one that goes back up in source order. Inside a
/// column the cards are ordered by where the cards that use them are, then
/// by source order.
fn columns_of(lane: &[usize], uses: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let members: HashSet<usize> = lane.iter().copied().collect();
    let edges: Vec<(usize, usize)> = uses.iter().copied().filter(|(from, to)| members.contains(from) && members.contains(to)).collect();
    // Depth-first in source order: an edge to a card still on the stack is a back edge.
    let mut state: HashMap<usize, u8> = HashMap::new();
    let mut forward: Vec<(usize, usize)> = Vec::new();
    fn visit(at: usize, edges: &[(usize, usize)], state: &mut HashMap<usize, u8>, forward: &mut Vec<(usize, usize)>) {
        state.insert(at, 1);
        for &(from, to) in edges.iter().filter(|(from, _)| *from == at) {
            match state.get(&to).copied().unwrap_or(0) {
                0 => {
                    forward.push((from, to));
                    visit(to, edges, state, forward);
                }
                2 => forward.push((from, to)),
                _ => {}
            }
        }
        state.insert(at, 2);
    }
    for &card in lane {
        let used = edges.iter().any(|&(_, to)| to == card);
        if !used && !state.contains_key(&card) {
            visit(card, &edges, &mut state, &mut forward);
        }
    }
    for &card in lane {
        if !state.contains_key(&card) {
            visit(card, &edges, &mut state, &mut forward);
        }
    }
    // Longest path from the cards nothing uses.
    let mut rank: HashMap<usize, usize> = lane.iter().map(|&card| (card, 0)).collect();
    for _ in 0..lane.len() {
        let mut changed = false;
        for &(from, to) in &forward {
            let wanted = rank[&from] + 1;
            if rank[&to] < wanted {
                rank.insert(to, wanted);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let count = rank.values().copied().max().map_or(0, |most| most + 1);
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); count];
    for &card in lane {
        columns[rank[&card]].push(card);
    }
    // Under the cards that use it: the mean place of its users in the column before.
    for column in 1..count {
        let (before, rest) = columns.split_at_mut(column);
        let previous = &before[column - 1];
        let place = |card: usize| {
            let users: Vec<usize> =
                forward.iter().filter(|&&(_, to)| to == card).filter_map(|&(from, _)| previous.iter().position(|&p| p == from)).collect();
            if users.is_empty() { f32::INFINITY } else { users.iter().sum::<usize>() as f32 / users.len() as f32 }
        };
        rest[0].sort_by(|&a, &b| place(a).total_cmp(&place(b)).then(a.cmp(&b)));
    }
    columns
}

/// The width each card asks for, from the leaves up. A leaf is as wide as
/// its title or its widest line; a container as wide as its own content or
/// its widest child, since its children are stacked. Never under
/// `MIN_SCOPE_WIDTH`.
fn natural_widths(blocks: &[Block], children: &[Vec<usize>], widths: &[f32]) -> Vec<f32> {
    let (name_advance, small_advance) = TITLE_ADVANCE;
    let mut natural = vec![0.0_f32; blocks.len()];
    // A block comes before the blocks inside it, so the reverse order is leaves first.
    for (index, block) in blocks.iter().enumerate().rev() {
        if block.kind == BlockKind::Statement {
            continue;
        }
        // The icon and the padding, then the name over the kind, the note and the visibility.
        let small = block.label.len() + 14;
        let title = if block.anon {
            0.0
        } else {
            38.0 + (block.name.chars().count() as f32 * name_advance).max(small as f32 * small_advance) + CARD_INSET * 2.0
        };
        let kids = &children[index];
        let widest_kid = kids.iter().map(|&kid| natural[kid] + CARD_INSET * 2.0).fold(0.0_f32, f32::max);
        // The lines of the block that are in none of its cards.
        let mut widest = 0.0_f32;
        let mut line = block.lead;
        for &kid in kids {
            let kid = &blocks[kid];
            widest = (line..kid.lead.min(widths.len())).map(|at| widths[at]).fold(widest, f32::max);
            line = line.max(kid.end + 1);
        }
        widest = (line..(block.end + 1).min(widths.len())).map(|at| widths[at]).fold(widest, f32::max);
        // The text starts a little inside its well, and the well inside the card.
        let own = widest + CARD_INSET * 4.0;
        natural[index] = title.max(own).max(widest_kid).max(MIN_SCOPE_WIDTH);
    }
    natural
}

/// Where the next thing of a card goes while it is filled.
struct Flow {
    /// The card being filled; the file is the index after the last block.
    owner: usize,
    x: std::ops::Range<f32>,
    y: f32,
    /// Something is already placed: what comes next leaves a gap.
    placed: bool,
    /// Blank lines take no room and end a well: the file and its containers.
    collapse: bool,
}

impl Packing<'_> {
    /// Fill a card in source order, in world pixels across and rows down. A
    /// card has its title on top and its wells and children inset; the
    /// cards inside it are stacked, each at its own width, with the runs of
    /// its own lines between them. Statements are plain rows: they are not
    /// cards here. Returns the row under the card.
    fn place(
        &self,
        layout: &mut CardLayout,
        card: usize,
        lines: std::ops::Range<usize>,
        x: std::ops::Range<f32>,
        top: f32,
    ) -> f32 {
        let block = &self.blocks[card];
        let (inner, y) = if block.anon {
            // A const is its well: no title and no inset.
            (x.clone(), top)
        } else {
            (x.start + CARD_INSET..x.end - CARD_INSET, top + TITLE_ROWS)
        };
        let mut flow = Flow {
            owner: card,
            x: inner.clone(),
            y,
            placed: false,
            collapse: block.kind == BlockKind::Type,
        };
        let inner_width = inner.end - inner.start;
        let mut source = lines.start;
        for (child, lead) in self.complete_children(card, lines.clone()) {
            self.place_rows(layout, &mut flow, source..lead);
            let end = (self.blocks[child].end + 1).min(lines.end);
            let wanted = self.natural[child].min(inner_width);
            if flow.placed {
                flow.y += CARD_GAP_ROWS;
            }
            flow.y = self.place(layout, child, lead..end, inner.start..inner.start + wanted, flow.y);
            flow.placed = true;
            source = end;
        }
        self.place_rows(layout, &mut flow, source..lines.end);
        let mut y = flow.y;
        if !block.anon {
            y += CARD_PAD_ROWS;
        }
        layout.cards[card] = Rect::from_min_max(Pos2::new(x.start, top), Pos2::new(x.end, y));
        y
    }

    /// Gives `lines` their rows in the card being filled and records the
    /// wells they make. Blank lines at either end of the run take no room;
    /// between lines of code they do the same in the file and in a container,
    /// where they also end a well, and keep their row inside a function.
    fn place_rows(&self, layout: &mut CardLayout, flow: &mut Flow, lines: std::ops::Range<usize>) {
        let is_blank = |line: usize| self.blank.get(line).copied().unwrap_or(true);
        let first = lines.clone().find(|&line| !is_blank(line));
        let last = lines.clone().rev().find(|&line| !is_blank(line));
        let mut well_top: Option<f32> = None;
        for line in lines {
            let inside = first.is_some_and(|first| line >= first) && last.is_some_and(|last| line <= last);
            if !inside || (flow.collapse && is_blank(line)) {
                if let Some(top) = well_top.take() {
                    flow.close_well(layout, top);
                }
                layout.rows[line] = Rect::from_min_max(Pos2::new(flow.x.start, flow.y), Pos2::new(flow.x.end, flow.y));
                continue;
            }
            if well_top.is_none() {
                if flow.placed {
                    flow.y += CARD_GAP_ROWS;
                }
                well_top = Some(flow.y);
                flow.y += WELL_PAD_ROWS;
            }
            layout.rows[line] = Rect::from_min_max(Pos2::new(flow.x.start, flow.y), Pos2::new(flow.x.end, flow.y + 1.0));
            flow.y += 1.0;
        }
        if let Some(top) = well_top {
            flow.close_well(layout, top);
        }
    }

    /// The children of `parent` that get a card, each with the line its card
    /// starts on: its doc comments and attributes when they are its own.
    fn complete_children(&self, parent: usize, lines: std::ops::Range<usize>) -> Vec<(usize, usize)> {
        let mut after = match self.blocks.get(parent) {
            Some(block) => block.start + 1,
            None => lines.start,
        };
        self.children[parent]
            .iter()
            .copied()
            .filter_map(|child| {
                let b = &self.blocks[child];
                if b.kind == BlockKind::Statement || b.start < after || b.start >= lines.end {
                    return None;
                }
                let lead = b.lead.clamp(after, b.start);
                after = b.end + 1;
                Some((child, lead))
            })
            .collect()
    }
}

impl Flow {
    /// Ends the well that started at `top`, under its last line.
    fn close_well(&mut self, layout: &mut CardLayout, top: f32) {
        self.y += WELL_PAD_ROWS;
        layout.wells[self.owner].push(Rect::from_min_max(Pos2::new(self.x.start, top), Pos2::new(self.x.end, self.y)));
        self.placed = true;
    }
}

/// The uses between the cards of the top level of a file, by block index:
/// a card uses another when a name in it is the other's name. A name is
/// read from the syntax tree, so comments and strings do not count. Where
/// two top-level cards have the name, the one that is not an `impl` wins
/// (an `impl X` uses its `struct X`); a name only a card inside a top-level
/// one has counts for that one when no other has it. Modules are not used:
/// `mod x;` stays with the file's loose things.
fn top_level_uses(tree: &tree_sitter::Tree, source: &str, blocks: &[Block]) -> Vec<(usize, usize)> {
    // The top-level card each block is in.
    let mut top_of = vec![usize::MAX; blocks.len()];
    let mut stack: Vec<usize> = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        stack.truncate(block.depth);
        top_of[index] = stack.first().copied().unwrap_or(index);
        stack.push(index);
    }
    let tops: Vec<usize> = (0..blocks.len()).filter(|&index| blocks[index].depth == 0 && blocks[index].kind != BlockKind::Statement).collect();
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    let mut inner: HashMap<&str, Option<usize>> = HashMap::new();
    for (index, block) in blocks.iter().enumerate() {
        if block.kind == BlockKind::Statement || block.name.is_empty() || block.label == "module" {
            continue;
        }
        if block.depth == 0 {
            let better = by_name.get(block.name.as_str()).is_none_or(|&known| blocks[known].label == "impl" && block.label != "impl");
            if better {
                by_name.insert(&block.name, index);
            }
        } else {
            // A name of cards inside two different top-level cards says nothing.
            let entry = inner.entry(&block.name).or_insert(Some(top_of[index]));
            if *entry != Some(top_of[index]) {
                *entry = None;
            }
        }
    }
    let user_at = |line: usize| {
        let at = tops.partition_point(|&index| blocks[index].end < line);
        tops.get(at).copied().filter(|&index| blocks[index].lead <= line)
    };
    let mut uses: HashSet<(usize, usize)> = HashSet::new();
    let mut cursor = tree.walk();
    let mut descend = true;
    loop {
        let node = cursor.node();
        if descend && node.child_count() == 0 && node.kind().ends_with("identifier") {
            let name = node.utf8_text(source.as_bytes()).unwrap_or_default();
            let used = by_name.get(name).copied().or_else(|| inner.get(name).copied().flatten());
            if let (Some(user), Some(used)) = (user_at(node.start_position().row), used)
                && user != used
            {
                uses.insert((user, used));
            }
        }
        if descend && !node.kind().contains("comment") && !node.kind().contains("string") && cursor.goto_first_child() {
            continue;
        }
        if cursor.goto_next_sibling() {
            descend = true;
            continue;
        }
        if !cursor.goto_parent() {
            break;
        }
        descend = false;
    }
    let mut uses: Vec<(usize, usize)> = uses.into_iter().collect();
    uses.sort_unstable();
    uses
}

impl FileBlocks {
    #[cfg(test)]
    fn parse(path: &std::path::Path, source: &str) -> Self {
        Self::from_tree(parse_tree(path, source).as_ref().map(|(_, tree)| tree), source)
    }

    /// The blocks of a tree already parsed from `source` (`None`: no grammar).
    fn from_tree(tree: Option<&tree_sitter::Tree>, source: &str) -> Self {
        let mut blocks = Self(Vec::new());
        if let Some(tree) = tree {
            blocks.walk(tree.root_node(), source, 0, false);
        }
        blocks
    }

    fn walk(&mut self, node: Node<'_>, source: &str, depth: usize, in_callable: bool) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if self.0.len() == MAX_BLOCKS || depth == MAX_DEPTH {
                return;
            }
            self.visit(
                child,
                source,
                depth,
                in_callable && is_body(node.kind()),
                in_callable,
            );
        }
    }

    fn visit(
        &mut self,
        node: Node<'_>,
        source: &str,
        depth: usize,
        is_statement: bool,
        in_callable: bool,
    ) {
        let kind = node.kind();
        if node.is_error() || kind.contains("comment") || kind == "attribute_item" {
            return;
        }
        if let Some((group, label)) = declaration(node) {
            self.0.push(Block::new(node, source, depth, group, label));
            let owner = callable_initializer(node).unwrap_or(node);
            if let Some(body) = owner
                .child_by_field_name("body")
                .filter(|body| is_body(body.kind()))
            {
                self.walk(body, source, depth + 1, group == BlockKind::Callable);
            }
            return;
        }
        if is_statement && !is_body(kind) {
            // Rust wraps some control expressions in an expression statement.
            let owner = (kind == "expression_statement")
                .then(|| node.named_child(0))
                .flatten()
                .unwrap_or(node);
            self.0.push(Block::new(
                node,
                source,
                depth,
                BlockKind::Statement,
                statement_label(owner.kind()),
            ));
            self.walk(owner, source, depth + 1, true);
        } else if is_body(kind)
            || matches!(
                kind,
                "export_statement"
                    | "decorated_definition"
                    | "else_clause"
                    | "elif_clause"
                    | "catch_clause"
                    | "finally_clause"
                    | "match_arm"
            )
        {
            self.walk(node, source, depth, in_callable);
        }
    }
}

/// The construct each block draws: the one the model found on the block's
/// first line with the same word (`const` and `static` are `value` to the
/// canvas), preferring the one with the same name when a line holds several.
fn link_blocks(blocks: &[Block], constructs: &[Construct]) -> Vec<Option<usize>> {
    let mut by_line: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, construct) in constructs.iter().enumerate() {
        if construct.parent.is_some() && !matches!(construct.kind, ConstructKind::Header | ConstructKind::Footer) {
            by_line.entry(construct.decl_line).or_default().push(at);
        }
    }
    blocks
        .iter()
        .map(|block| {
            if block.kind == BlockKind::Statement {
                return None;
            }
            let on_line = by_line.get(&block.start)?;
            let same_word = |at: &&usize| {
                let word = constructs[**at].kind.label();
                word == block.label || (block.label == "value" && matches!(word, "const" | "static"))
            };
            let candidates: Vec<usize> = on_line.iter().filter(same_word).copied().collect();
            candidates
                .iter()
                .copied()
                .find(|&at| constructs[at].name == block.name)
                .or(candidates.first().copied())
        })
        .collect()
}

/// Cache keyed by node and its source revision, pruned when files close.
#[derive(Default)]
pub struct SemanticCache(HashMap<u64, CachedFile>);

struct CachedFile {
    hash: u64,
    blocks: FileBlocks,
    /// The model's reading of the same file: what each block is, as the model
    /// names it (hue, kind, access).
    constructs: Vec<Construct>,
    /// For each block, the index of its construct in `constructs`.
    owners: Vec<Option<usize>>,
    /// For a type with impls in the file, what its card adds: `+ 2 impls`.
    notes: HashMap<usize, String>,
    /// The uses between the cards of the top level, by block index.
    uses: Vec<(usize, usize)>,
    lines: usize,
    /// Where the cards are at Module and at Code: the same at both.
    layout: CardLayout,
    char_width: f32,
}

impl CachedFile {
    /// Where the cards are: Module draws the Code layout without the code.
    fn layout(&self, _mode: CanvasMode) -> &CardLayout {
        &self.layout
    }

    fn new(node: &FileNode, char_width: f32) -> Self {
        // One parse for the blocks, the constructs and the uses: it is most of the cost.
        let parsed = parse_tree(&node.path, &node.content);
        let blocks = FileBlocks::from_tree(parsed.as_ref().map(|(_, tree)| tree), &node.content);
        let constructs = scopes::extract_parsed(&node.path, &node.content, parsed.as_ref());
        let notes = crate::model::groups::type_groups(&constructs).into_iter().map(|group| (group.ty, group.note())).collect();
        let owners = link_blocks(&blocks.0, &constructs);
        let mut blocks = blocks;
        // A card begins at the doc comments and attributes of its construct,
        // as far up as no blank line comes between them and the declaration.
        let blank: Vec<bool> = node.content.lines().map(|line| line.trim().is_empty()).collect();
        for (block, owner) in blocks.0.iter_mut().zip(&owners) {
            if let Some(construct) = owner.and_then(|at| constructs.get(at)) {
                let first = construct.lines.start.min(block.start);
                block.lead = (first..block.start)
                    .rev()
                    .find(|&line| blank.get(line).copied().unwrap_or(true))
                    .map_or(first, |line| line + 1);
            }
        }
        let uses = parsed.as_ref().map_or_else(Vec::new, |(_, tree)| top_level_uses(tree, &node.content, &blocks.0));
        Self {
            owners,
            notes,
            constructs,
            hash: node.content_hash,
            lines: node.code_lines(),
            layout: CardLayout::flow(&blocks.0, &uses, node, char_width),
            uses,
            char_width,
            blocks,
        }
    }
}

impl SemanticCache {
    pub fn retain(&mut self, mut is_open: impl FnMut(u64) -> bool) {
        self.0.retain(|&id, _| is_open(id));
    }

    /// [`Self::prepare`] for many files: the ones never seen or whose text
    /// changed are parsed several at a time (opening a folder's files parses
    /// hundreds at once, twice each), the others only follow their line count
    /// and the code metrics.
    pub fn prepare_all<'a>(&mut self, nodes: impl IntoIterator<Item = &'a FileNode>, char_width: f32) {
        use rayon::prelude::*;
        let (new, known): (Vec<&FileNode>, Vec<&FileNode>) =
            nodes.into_iter().partition(|node| self.0.get(&node.id).is_none_or(|entry| entry.hash != node.content_hash));
        if !new.is_empty() {
            let _span = tracing::debug_span!("semantic blocks", files = new.len()).entered();
            let built: Vec<(u64, CachedFile)> = new.par_iter().map(|node| (node.id, CachedFile::new(node, char_width))).collect();
            self.0.extend(built);
        }
        for node in known {
            self.prepare(node, char_width);
        }
    }

    pub fn prepare(&mut self, node: &FileNode, char_width: f32) {
        let entry = self
            .0
            .entry(node.id)
            .or_insert_with(|| CachedFile::new(node, char_width));
        if entry.hash != node.content_hash {
            *entry = CachedFile::new(node, char_width);
        } else if entry.lines != node.code_lines() || entry.char_width != char_width {
            entry.lines = node.code_lines();
            entry.layout = CardLayout::flow(&entry.blocks.0, &entry.uses, node, char_width);
            entry.char_width = char_width;
        }
    }

    /// The construct the model has for the `index`-th block of a file.
    pub fn construct_of(&self, id: u64, index: usize) -> Option<&Construct> {
        let file = self.0.get(&id)?;
        file.constructs.get((*file.owners.get(index)?)?)
    }

    /// The cards of a file as the Module level places them, each with its
    /// hue and how many cards it is inside, then the wells of the file (its
    /// lines that are in no card) and the size of the layout (world pixels
    /// across, rows down): what the ghosts of the Package level are made
    /// from. `None` until the file has been prepared, and for a file without
    /// cards.
    pub fn module_shapes(&self, id: u64) -> Option<(Vec<CardShape>, &[Rect], egui::Vec2)> {
        let file = self.0.get(&id).filter(|_| self.has_blocks(id))?;
        let blocks = &file.blocks.0;
        // A card is one deeper than the nearest card it is inside.
        let mut inside: Vec<(usize, usize)> = Vec::new();
        let mut shapes = Vec::new();
        for (index, (block, rect)) in blocks.iter().zip(&file.layout.cards).enumerate() {
            inside.retain(|&(end, _)| block.start <= end);
            if block.kind == BlockKind::Statement || !rect.is_positive() {
                continue;
            }
            let depth = inside.last().map_or(0, |&(_, depth)| depth + 1);
            let construct = file.owners.get(index).copied().flatten().and_then(|at| file.constructs.get(at));
            let hue = (!block.anon).then(|| construct.and_then(|construct| construct.hue).unwrap_or_else(|| block_hue(block.kind)));
            shapes.push(CardShape { rect: *rect, hue, depth });
            inside.push((block.end, depth));
        }
        let wells = file.layout.wells.last().map_or(&[][..], Vec::as_slice);
        Some((shapes, wells, egui::vec2(file.layout.width, file.layout.height)))
    }

    /// The size of a prepared file's cards at Module and Code: world pixels
    /// across and rows down. `None` for a file without cards, which is drawn
    /// as its source at every level.
    pub fn flow_size(&self, id: u64) -> Option<egui::Vec2> {
        let file = self.0.get(&id).filter(|_| self.has_blocks(id))?;
        Some(egui::vec2(file.layout.width, file.layout.height))
    }

    pub fn has_blocks(&self, id: u64) -> bool {
        self.0
            .get(&id)
            .is_some_and(|file| file.layout.cards.iter().any(|rect| rect.is_positive()))
    }

    pub fn code_rows(&self, id: u64, mode: CanvasMode) -> Option<&[Rect]> {
        (mode == CanvasMode::Code && self.has_blocks(id))
            .then(|| self.0.get(&id).map(|file| file.layout.rows.as_slice()))
            .flatten()
    }

    /// Selecting a declaration in Module mode uses the same definition
    /// identity as the dependency graph, even without an LSP name lookup.
    pub fn symbol_at(&self, id: u64, point: Pos2, area: &CardArea) -> Option<SelectedSymbol> {
        self.card_at(id, point, area).map(|(symbol, _)| symbol)
    }

    /// The innermost named declaration under `point` and the card it is
    /// drawn in (screen).
    pub fn card_at(&self, id: u64, point: Pos2, area: &CardArea) -> Option<(SelectedSymbol, Rect)> {
        let file = self.0.get(&id)?;
        let (block, rect) = file
            .blocks
            .0
            .iter()
            .zip(&file.layout(area.mode).cards)
            .rev()
            .find_map(|(block, tile)| {
                let rect = area.project_card(*tile)?;
                (block.kind != BlockKind::Statement && block.name_span.is_some() && rect.contains(point))
                    .then_some((block, rect))
            })?;
        let symbol = SelectedSymbol {
            node_id: id,
            name_span: block.name_span?,
            span: LineSpan {
                start: block.start,
                end: block.end,
            },
            label: block.label.to_owned(),
        };
        Some((symbol, rect))
    }

    /// The card that starts on `line` of a file, on the screen: at Code or
    /// Module, whichever `area` is at.
    pub fn card_starting_at(&self, id: u64, line: usize, area: &CardArea) -> Option<Rect> {
        let file = self.0.get(&id)?;
        let positions = &file.layout(area.mode).cards;
        file.blocks
            .0
            .iter()
            .zip(positions)
            .find(|(block, _)| block.kind != BlockKind::Statement && block.start == line)
            .and_then(|(_, tile)| area.project_card(*tile))
    }

    pub fn tile_for_line(&self, id: u64, line: usize, area: &CardArea) -> Option<Rect> {
        let file = self.0.get(&id)?;
        if line >= file.lines {
            return None;
        }
        file.blocks
            .0
            .iter()
            .zip(&file.layout.cards)
            .rev()
            .filter(|(block, _)| (block.lead..=block.end).contains(&line))
            .find_map(|(_, tile)| area.project_card(*tile))
    }

    pub fn paint(
        &self,
        painter: &egui::Painter,
        id: u64,
        area: CardArea,
        selected: &[SelectedSymbol],
        pointer: Option<Pos2>,
        marks: CardMarks<'_>,
    ) {
        let Some(file) = self.0.get(&id) else {
            return;
        };
        let layout = file.layout(area.mode);
        let positions = &layout.cards;
        // The card under the pointer is the innermost one that holds it.
        let hovered = pointer.and_then(|at| {
            file.blocks.0.iter().zip(positions).rposition(|(block, tile)| {
                block.kind != BlockKind::Statement && area.project_card(*tile).is_some_and(|rect| rect.contains(at))
            })
        });
        // The lines of the file that are in no card: its own wells. Under the
        // cards, the frames of the groups of cards that use one another.
        let neutral = scope_palette(Hue::File);
        for lane in &layout.lanes {
            paint_lane(painter, area.code_rect(*lane), neutral);
        }
        for well in layout.wells.last().into_iter().flatten() {
            paint_well(painter, area.code_rect(*well), neutral);
        }
        for (index, (block, tile)) in file.blocks.0.iter().zip(positions).enumerate() {
            let construct = file.owners.get(index).copied().flatten().and_then(|at| file.constructs.get(at));
            let wells: &[Rect] = layout.wells.get(index).map_or(&[], Vec::as_slice);
            let rect = area.project_card(*tile);
            let Some(rect) = rect else {
                continue;
            };
            let active = block.name_span.is_some_and(|span| {
                selected
                    .iter()
                    .any(|s| s.node_id == id && s.name_span == span)
            });
            let header_height = area.line_h * TITLE_ROWS;
            // With a card selected, a card that holds none of the lines the
            // selection and its wires are on is not part of what is read.
            let card = block.kind != BlockKind::Statement;
            let dimmed = marks.related.is_some_and(|lines| !lines.iter().any(|line| (block.start..=block.end).contains(line)));
            let state = CardState {
                active: active || (card && marks.focused == Some(block.start)),
                hovered: hovered == Some(index),
                dimmed: dimmed && !active,
                traced: card && marks.traced == Some(block.start),
                change: marks.changed.filter(|_| card).and_then(|changed| changed.get(&block.start).copied()),
                ..CardState::default()
            };
            // A type's card says how many impls of the file go with it.
            let note = file.owners.get(index).copied().flatten().and_then(|at| file.notes.get(&at)).map(String::as_str);
            paint_card(painter, &area, block, construct, rect, header_height, state, note, wells);
        }
    }
}

pub struct CardArea {
    pub file: Rect,
    pub first_line_y: f32,
    pub line_h: f32,
    /// Rows of the file's body: its code lines and its extra rows.
    pub body_rows: f32,
    pub zoom: f32,
    pub mode: CanvasMode,
}

impl CardArea {
    /// A card of the layout on the screen, a pixel inside its rows so two
    /// cards one under the other do not touch.
    fn project_card(&self, rect: Rect) -> Option<Rect> {
        if !rect.is_positive() {
            return None;
        }
        let mut projected = self.code_rect(rect);
        projected.min.y += self.zoom;
        projected.max.y -= self.zoom;
        Some(projected)
    }

    fn code_rect(&self, rect: Rect) -> Rect {
        let at = |p: Pos2| {
            Pos2::new(
                self.file.left() + p.x * self.file.width(),
                self.first_line_y + p.y * self.line_h,
            )
        };
        Rect::from_min_max(at(rect.min), at(rect.max))
    }
}

pub struct CodeRows<'a> {
    pub area: CardArea,
    pub projected: Option<&'a [Rect]>,
    pub visible_lines: usize,
    /// The row after the code rows, where a long file's marker is.
    pub tail_row: f32,
}

impl CodeRows<'_> {
    pub fn row(&self, line: usize) -> Option<Rect> {
        if line >= self.visible_lines {
            return None;
        }
        let area = &self.area;
        let rect = match self.projected {
            Some(rows) => rows.get(line).copied().unwrap_or_else(|| {
                // The marker row of a long file, below the cards.
                let y = self.tail_row + (line - rows.len().min(line)) as f32;
                Rect::from_min_max(Pos2::new(0.0, y), Pos2::new(1.0, y + 1.0))
            }),
            None => Rect::from_min_max(Pos2::new(0.0, line as f32), Pos2::new(1.0, line as f32 + 1.0)),
        };
        Some(area.code_rect(rect))
    }

    pub fn text_origin(&self, row: Rect) -> Pos2 {
        // In a card the code starts a little inside its well; there is no
        // gutter of line numbers.
        let pad = if self.projected.is_some() { CARD_INSET } else { crate::nodes::file_node::CODE_PAD_X };
        row.left_top() + egui::vec2(pad * self.area.zoom, 0.0)
    }

    pub fn line_at(&self, point: Pos2) -> Option<usize> {
        if self.projected.is_some() {
            return (0..self.visible_lines).find(|&line| {
                self.row(line).is_some_and(|r| {
                    point.x >= r.left()
                        && point.x < r.right()
                        && point.y >= r.top()
                        && point.y < r.bottom()
                })
            });
        }
        let dy = point.y - self.area.first_line_y;
        let line = (dy / self.area.line_h) as usize;
        (dy >= 0.0 && line < self.visible_lines).then_some(line)
    }

    pub fn each_range(&self, start: usize, end: usize, mut f: impl FnMut(Rect)) {
        let Some(first) = self.row(start) else { return };
        if self.projected.is_none() {
            let last = self.row(end.min(self.visible_lines - 1)).unwrap_or(first);
            if start <= end {
                f(first.union(last));
            }
        } else {
            for line in start..=end.min(self.visible_lines - 1) {
                if let Some(rect) = self.row(line) {
                    f(rect);
                }
            }
        }
    }
}

/// A lane: the frame of a group of cards that use one another, on a ground
/// a little darker than the file's.
fn paint_lane(painter: &egui::Painter, rect: Rect, palette: ScopePalette) {
    if !rect.is_positive() || !painter.clip_rect().intersects(rect) {
        return;
    }
    painter.rect(rect, 3.0, palette.well.gamma_multiply(0.6), egui::Stroke::new(1.0_f32, palette.border), egui::StrokeKind::Inside);
}

/// A well: the darker ground a run of code lines is on, with a faint outline.
fn paint_well(painter: &egui::Painter, rect: Rect, palette: ScopePalette) {
    if rect.height() < 1.0 || !painter.clip_rect().intersects(rect) {
        return;
    }
    painter.rect(rect, 2.0, palette.well, egui::Stroke::new(1.0_f32, palette.border.gamma_multiply(0.45)), egui::StrokeKind::Inside);
}

/// What the selection or the trace says of the cards of one file.
#[derive(Debug, Default, Clone, Copy)]
pub struct CardMarks<'a> {
    /// The lines that are part of what is being read; `None` when nothing
    /// is. A card that holds none of them is veiled.
    pub related: Option<&'a HashSet<usize>>,
    /// The first line of the card being traced.
    pub traced: Option<usize>,
    /// The first line of the card in focus in the trace tray.
    pub focused: Option<usize>,
    /// The cards that changed in the comparison of the Changes panel, by
    /// their first line.
    pub changed: Option<&'a HashMap<usize, crate::git::structural::ChangeState>>,
}

/// How a card is shown besides what it is.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CardState {
    /// It is the selection: it has the focus ring.
    pub active: bool,
    /// The pointer is on it: its outline is brighter.
    pub hovered: bool,
    /// It is not part of what is being read: it is veiled.
    pub dimmed: bool,
    /// It is not written in the code: its outline is dashed.
    pub inferred: bool,
    /// It is the construct the trace tray reads: it has a gold ring.
    pub traced: bool,
    /// It changed in the comparison being read: it has a diff dot.
    pub change: Option<crate::git::structural::ChangeState>,
}

#[allow(clippy::too_many_arguments)]
fn paint_card(
    painter: &egui::Painter,
    area: &CardArea,
    block: &Block,
    construct: Option<&Construct>,
    rect: Rect,
    header_height: f32,
    state: CardState,
    note: Option<&str>,
    wells: &[Rect],
) {
    if !rect.is_positive() || !painter.clip_rect().intersects(rect) || rect.height() < 2.0 {
        return;
    }
    let code = area.mode == CanvasMode::Code;
    let palette = scope_palette(construct.and_then(|c| c.hue).unwrap_or_else(|| block_hue(block.kind)));
    let geometry = LevelGeometry::for_mode(area.mode);
    let outline_width = geometry.px(geometry.scope_border, area.zoom).max(1.0);
    let header = Rect::from_min_max(rect.min, Pos2::new(rect.right(), (rect.top() + header_height).min(rect.bottom())));
    let label = match construct {
        Some(construct) => card_style::HeaderLabel::of(construct),
        None => card_style::HeaderLabel { icon: None, name: &block.name, kind: block.label, access: None, note: None, gate: None },
    }
    .with_note(note);
    // The largest size that fits the header, or none when that cannot be read.
    let name_size = geometry.scope_title_px(area.zoom, MIN_LABEL_PX);
    let readable = header.height() >= name_size * 1.15;
    if block.kind == BlockKind::Statement {
        // A statement is a light tint of the Module map, not a card.
        let stroke = egui::Stroke::new(outline_width, palette.color.gamma_multiply(0.56));
        painter.rect(rect, 2.0, palette.color.gamma_multiply(0.06), stroke, egui::StrokeKind::Inside);
        if readable {
            let clip = painter.with_clip_rect(header.intersect(painter.clip_rect()));
            card_style::paint_header(&clip, header, name_size, area.zoom, !code, label, palette);
        }
        return;
    }
    let outline = egui::Stroke::new(outline_width, if state.hovered { palette.color } else { palette.border });
    if block.anon {
        // A const or a static is a well of code without a title.
        paint_well(painter, rect, scope_palette(Hue::File));
        if state.hovered {
            painter.rect_stroke(rect, 2.0, outline, egui::StrokeKind::Inside);
        }
        if state.dimmed {
            card_style::paint_veil(painter, rect);
        }
        if let Some(change) = state.change {
            card_style::paint_diff_dot(painter, rect, geometry.px(geometry.diff_dot, area.zoom), change);
        }
        if state.traced {
            card_style::paint_ring(painter, rect, area.zoom, crate::ui::tokens::tokens().trace_gold);
        }
        return;
    }
    if state.inferred {
        painter.rect_filled(rect, 2.0, palette.bg);
        card_style::paint_dashed_rect(painter, rect.shrink(outline_width * 0.5), outline);
    } else {
        painter.rect(rect, 2.0, palette.bg, outline, egui::StrokeKind::Inside);
    }
    // A function has a stripe on both edges, a field on the left, a container none.
    let (stripe, sides) = match construct {
        Some(construct) => (card_style::stripe_width(construct.kind, geometry, area.zoom), card_style::StripeSides::of(construct.kind)),
        None => (
            geometry.px(geometry.stripe, area.zoom),
            match block.kind {
                BlockKind::Callable => card_style::StripeSides::Both,
                BlockKind::Value => card_style::StripeSides::Left,
                BlockKind::Type | BlockKind::Statement => card_style::StripeSides::None,
            },
        ),
    };
    let (stripe_left, stripe_right) = sides.insets(stripe);
    // A constructor is hatched over its whole card, under its code.
    if construct.is_some_and(card_style::is_constructor) {
        card_style::paint_hatch(painter, rect.shrink(outline_width), area.zoom, card_style::hatch_color(palette));
    }
    // The card's own lines sit in darker wells; the cards inside it are on
    // its fill, between them.
    for well in wells {
        paint_well(painter, area.code_rect(*well), palette);
    }
    card_style::paint_stripe(painter, rect, stripe, sides, palette.border);
    if readable {
        let text = Rect::from_min_max(Pos2::new(header.left() + stripe_left, header.top()), Pos2::new(header.right() - stripe_right, header.bottom()));
        let clip = painter.with_clip_rect(text.intersect(painter.clip_rect()));
        card_style::paint_header(&clip, text, name_size, area.zoom, !code, label, palette);
    }
    if state.dimmed {
        card_style::paint_veil(painter, rect);
    }
    if let Some(change) = state.change {
        card_style::paint_diff_dot(painter, rect, geometry.px(geometry.diff_dot, area.zoom), change);
    }
    if state.traced {
        card_style::paint_ring(painter, rect, area.zoom, crate::ui::tokens::tokens().trace_gold);
    } else if state.active {
        card_style::paint_focus_ring(painter, rect, area.zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, BlockKind, CanvasMode, CardLayout, ConstructKind, FileBlocks, SemanticCache, CARD_INSET, MAX_LINE_CHARS, TITLE_ROWS, WELL_PAD_ROWS, link_blocks};
    use crate::ui::tokens::MIN_SCOPE_WIDTH;
    use std::path::Path;

    fn rust_node(source: &str) -> crate::nodes::file_node::FileNode {
        crate::nodes::file_node::FileNode::new(1, "lib.rs".into(), source.into(), egui::Pos2::ZERO)
    }

    /// The layout of `blocks` with no uses between them: every card in the
    /// loose column.
    fn code(blocks: &FileBlocks, node: &crate::nodes::file_node::FileNode) -> CardLayout {
        CardLayout::flow(&blocks.0, &[], node, 7.0)
    }

    #[test]
    fn preparing_many_files_at_once_gives_what_preparing_each_gives() {
        use crate::nodes::file_node::FileNode;
        let sources = [
            "impl Counter {\n    fn count(&self) -> usize {\n        1\n    }\n}\n",
            "fn a() {}\nstruct B;\n",
            "// nothing\n",
        ];
        let nodes: Vec<FileNode> = sources
            .iter()
            .enumerate()
            .map(|(at, source)| FileNode::new(at as u64 + 1, format!("f{at}.rs").into(), (*source).into(), egui::Pos2::ZERO))
            .collect();
        let (mut one_by_one, mut at_once) = (SemanticCache::default(), SemanticCache::default());
        for node in &nodes {
            one_by_one.prepare(node, 7.0);
        }
        at_once.prepare_all(&nodes[..2], 7.0);
        at_once.prepare_all(&nodes, 7.0);
        for node in &nodes {
            assert_eq!(at_once.flow_size(node.id), one_by_one.flow_size(node.id), "{}", node.path.display());
            assert_eq!(at_once.has_blocks(node.id), one_by_one.has_blocks(node.id));
        }
        assert!(at_once.flow_size(1).is_some_and(|size| size.y > 5.0), "the impl is a card with a title");
    }

    #[test]
    fn a_card_has_a_title_above_its_first_line_and_holds_the_cards_inside_it() {
        let node = rust_node("impl Counter {\n    fn count(&self) -> usize {\n        let n = 1;\n        n\n    }\n}\n");
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = code(&blocks, &node);
        let (outer, inner) = (layout.cards[0], layout.cards[1]);
        // The title is the room between the top of a card and its first
        // well, and a row is a little inside its well.
        assert_eq!(layout.wells[0][0].top() - outer.top(), TITLE_ROWS);
        assert_eq!(layout.rows[0].top() - outer.top(), TITLE_ROWS + WELL_PAD_ROWS);
        assert_eq!(layout.rows[1].top() - inner.top(), TITLE_ROWS + WELL_PAD_ROWS);
        assert!(outer.contains_rect(inner), "{outer:?} holds {inner:?}");
        assert!(inner.left() > outer.left() && inner.right() < outer.right(), "the card inside is inset");
        // Rows stay in source order and never share a place.
        assert!(layout.rows.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()));
        // Two titles and the padding of two cards make the file taller.
        assert!(layout.height >= node.line_count as f32 + TITLE_ROWS * 2.0);
        assert!(layout.rows.iter().all(|row| row.bottom() <= layout.height));
    }

    #[test]
    fn a_statement_is_a_row_of_its_function_not_a_card() {
        let node = rust_node("fn count() -> usize {\n    let n = 1;\n    if n > 0 {\n        return n;\n    }\n    0\n}\n");
        let blocks = FileBlocks::parse(&node.path, &node.content);
        assert!(blocks.0.iter().any(|block| block.kind == BlockKind::Statement));
        let layout = code(&blocks, &node);
        for (index, block) in blocks.0.iter().enumerate() {
            let is_card = block.kind != BlockKind::Statement;
            assert_eq!(layout.cards[index].is_positive(), is_card, "{}", block.label);
        }
        // Its lines are as wide as the function's other rows.
        assert_eq!(layout.rows[1].left(), layout.rows[0].left());
        assert_eq!(layout.rows[3].left(), layout.rows[0].left());
    }

    #[test]
    fn a_file_is_as_large_as_its_cards_and_a_file_without_cards_has_no_size() {
        let mut cache = SemanticCache::default();
        let cards = rust_node("pub struct S {\n    n: u8,\n}\n");
        cache.prepare(&cards, 7.0);
        let size = cache.flow_size(1).expect("a file with cards");
        assert!(size.y >= 3.0 + TITLE_ROWS * 2.0, "{size:?}");
        assert!(size.x >= MIN_SCOPE_WIDTH, "{size:?}");
        let plain = crate::nodes::file_node::FileNode::new(2, "notes.txt".into(), "one\ntwo\n".into(), egui::Pos2::ZERO);
        cache.prepare(&plain, 7.0);
        assert_eq!(cache.flow_size(2), None);
        assert_eq!(cache.flow_size(3), None, "a file that was not read");
    }

    #[test]
    fn methods_of_a_class_are_stacked_and_every_line_keeps_one_row() {
        let source = "class Example {\n  first() {\n    return 1;\n  }\n\n  second() {\n    return 2;\n  }\n}\n";
        let node = crate::nodes::file_node::FileNode::new(1, "example.ts".into(), source.into(), egui::Pos2::ZERO);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = code(&blocks, &node);
        assert_eq!(layout.rows.len(), node.line_count);
        // Every line has a row; the blank line between the two methods has no height.
        assert!(layout.rows.iter().enumerate().all(|(line, row)| row.is_positive() == (line != 4)), "{:?}", layout.rows);
        assert_eq!(layout.rows[2].left(), layout.rows[6].left());
        assert!(layout.rows[2].bottom() <= layout.rows[6].top());
    }

    /// The Code layout of a Rust file as the cache builds it, with the
    /// blocks it is for.
    fn prepared(source: &str) -> (SemanticCache, crate::nodes::file_node::FileNode) {
        let node = rust_node(source);
        let mut cache = SemanticCache::default();
        cache.prepare(&node, 7.0);
        (cache, node)
    }

    #[test]
    fn a_long_file_cut_short_has_cards_only_for_the_lines_it_shows() {
        let source = "class Counter {\n  read() {}\n  reset() {}\n}\nfunction after() {}\n";
        let mut node = crate::nodes::file_node::FileNode::new(1, "example.ts".into(), source.into(), egui::Pos2::ZERO);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let all = code(&blocks, &node);
        assert!(all.cards.iter().all(|card| card.is_positive()));
        (node.collapsed, node.shown_lines) = (true, 2);
        let layout = code(&blocks, &node);
        assert!(all.height > layout.height);
        assert!(layout.cards[1].is_positive(), "`read` is on a line that is shown");
        assert!(!layout.cards[2].is_positive() && !layout.cards[3].is_positive());
    }

    #[test]
    fn a_card_starts_at_its_doc_comments_and_attributes() {
        let source = "use std::fmt;\n\n/// A set.\n#[derive(Debug)]\npub struct Set {\n    n: u8,\n}\n";
        let (cache, _) = prepared(source);
        let file = &cache.0[&1];
        let (blocks, layout) = (&file.blocks.0, &file.layout);
        assert_eq!((blocks[0].label, blocks[0].start, blocks[0].lead), ("struct", 4, 2), "the card is known by line 4 and begins at line 2");
        let card = layout.cards[0];
        // The doc comment and the attribute are rows inside the card, in its first well.
        for line in [2, 3, 4] {
            assert!(card.contains_rect(layout.rows[line]), "line {line} is in the card");
            assert!(layout.wells[0][0].contains_rect(layout.rows[line]), "line {line} is in the header well");
        }
        // The `use` line is above the card, in a well of the file.
        assert!(layout.rows[0].bottom() <= card.top());
        let of_file = layout.wells.last().unwrap();
        assert_eq!(of_file.len(), 1);
        assert!(of_file[0].contains_rect(layout.rows[0]));
        // A comment above a blank line is not the card's.
        let (loose, _) = prepared("/// Loose.\n\npub struct Set;\n");
        assert_eq!(loose.0[&1].blocks.0[0].lead, 2);
    }

    #[test]
    fn a_container_has_a_header_well_and_a_footer_well_with_its_cards_between() {
        let source = "impl Set {\n    /// One.\n    fn one(&self) {}\n\n    fn two(&self) {}\n}\n";
        let (cache, _) = prepared(source);
        let layout = &cache.0[&1].layout;
        let (outer, one, two) = (layout.cards[0], layout.cards[1], layout.cards[2]);
        let wells = &layout.wells[0];
        assert_eq!(wells.len(), 2, "the opening line and the closing brace: {wells:?}");
        let (header, footer) = (wells[0], wells[1]);
        assert!(header.contains_rect(layout.rows[0]) && footer.contains_rect(layout.rows[5]));
        // The cards are between the two wells, on the fill of the impl, not over a well.
        assert!(header.bottom() <= one.top() && one.bottom() <= footer.top() && two.bottom() <= footer.top());
        assert!(outer.contains_rect(header) && outer.contains_rect(footer));
        for card in [one, two] {
            assert!(!card.intersects(header) && !card.intersects(footer));
        }
        // A method is one well: its doc comment, its signature and its body.
        assert_eq!(layout.wells[1].len(), 1);
        assert!(layout.wells[1][0].contains_rect(layout.rows[1]) && layout.wells[1][0].contains_rect(layout.rows[2]));
    }

    #[test]
    fn blank_lines_between_cards_take_no_room_and_stay_inside_a_body() {
        let source = "fn one() {\n    let a = 1;\n\n    let b = 2;\n}\n\n\nfn two() {}\n\nuse std::fmt;\n";
        // Neither uses the other: the two functions are one under the other.
        let (cache, _) = prepared(source);
        let layout = &cache.0[&1].layout;
        // Inside the function the blank line keeps its row.
        assert_eq!(layout.rows[2].height(), 1.0);
        // Between the cards, and between a card and a line of the file, it has none.
        for line in [5, 6, 8] {
            assert_eq!(layout.rows[line].height(), 0.0, "line {line}");
        }
        // Every line still has a row, in source order.
        assert_eq!(layout.rows.len(), 10);
        assert!(layout.rows.windows(2).all(|pair| pair[0].bottom() <= pair[1].top()));
        assert!(layout.rows.iter().all(|row| row.bottom() <= layout.height));
    }

    #[test]
    fn a_const_is_a_well_without_a_title_and_use_lines_are_a_well_of_the_file() {
        let source = "use std::fmt;\nuse std::io;\n\nconst MAX: usize = 4;\n\nfn one() {}\n";
        let (cache, _) = prepared(source);
        let file = &cache.0[&1];
        let (blocks, layout) = (&file.blocks.0, &file.layout);
        let constant = blocks.iter().position(|block| block.label == "value").expect("the const is a block");
        assert!(blocks[constant].anon);
        // Its card is its well: the row starts where the card does, with no title above.
        let card = layout.cards[constant];
        assert_eq!(layout.wells[constant], vec![card]);
        assert_eq!(layout.rows[3].top() - card.top(), WELL_PAD_ROWS);
        // A function has a title above its well.
        let function = blocks.iter().position(|block| block.label == "function").unwrap();
        assert!(!blocks[function].anon);
        assert_eq!(layout.rows[5].top() - layout.cards[function].top(), TITLE_ROWS + WELL_PAD_ROWS);
        // The two `use` lines are one well of the file.
        let of_file = layout.wells.last().unwrap();
        assert_eq!(of_file.len(), 1);
        assert!(of_file[0].contains_rect(layout.rows[0]) && of_file[0].contains_rect(layout.rows[1]));
    }

    #[test]
    fn a_line_of_a_card_reaches_its_tile_from_the_doc_comment_on() {
        let (cache, node) = prepared("/// Doc.\nfn one() {\n}\n");
        let area = super::CardArea {
            file: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 200.0)),
            first_line_y: 20.0,
            line_h: 16.0,
            body_rows: cache.flow_size(1).map_or(node.line_count as f32, |size| size.y),
            zoom: 1.0,
            mode: CanvasMode::Module,
        };
        assert!(cache.tile_for_line(1, 1, &area).is_some());
        assert_eq!(cache.tile_for_line(1, 0, &area), cache.tile_for_line(1, 1, &area), "the doc comment is part of the card");
    }

    #[test]
    fn levels_step_one_at_a_time() {
        use CanvasMode::*;
        for (level, _) in CanvasMode::LEVELS {
            assert!(level.preset_zoom().is_some());
        }
        assert_eq!(Architecture.more_detail(), Some(Package));
        assert_eq!(Package.more_detail(), Some(Module));
        assert_eq!(Module.more_detail(), Some(Code));
        assert_eq!(Code.more_detail(), None);
        assert_eq!(Code.less_detail(), Some(Module));
        assert_eq!(Architecture.less_detail(), None);
    }

    #[test]
    fn a_level_is_named_for_commands_and_queries() {
        for level in [CanvasMode::Architecture, CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
            assert_eq!(CanvasMode::from_name(level.name()), Some(level));
        }
        assert_eq!(CanvasMode::from_name("MODULE"), Some(CanvasMode::Module));
        assert_eq!(CanvasMode::from_name("classic"), None, "legacy sessions are migrated, but commands cannot select Classic");
        assert_eq!(CanvasMode::from_name("zoomed"), None);
    }

    #[test]
    fn legacy_classic_settings_load_as_code() {
        assert_eq!(serde_json::from_str::<CanvasMode>("\"Classic\"").unwrap(), CanvasMode::Code);
        assert_eq!(serde_json::to_string(&CanvasMode::Code).unwrap(), "\"Code\"");
    }

    #[test]
    fn each_declared_block_is_linked_to_the_construct_the_model_names() {
        let source = "pub struct Counter {\n    n: u8,\n}\n\nimpl Counter {\n    pub fn read(&self) -> u8 {\n        let v = self.n;\n        v\n    }\n}\n\nconst LIMIT: u8 = 3;\n";
        let path = Path::new("lib.rs");
        let blocks = FileBlocks::parse(path, source);
        let constructs = crate::analysis::scopes::extract(path, source);
        let owners = link_blocks(&blocks.0, &constructs);
        let linked: Vec<_> = blocks
            .0
            .iter()
            .zip(&owners)
            .map(|(block, owner)| {
                (block.label, owner.map(|at| (constructs[at].name.as_str(), constructs[at].kind)))
            })
            .collect();
        assert_eq!(
            linked,
            [
                ("struct", Some(("Counter", ConstructKind::Struct))),
                ("field", Some(("n", ConstructKind::Field))),
                ("impl", Some(("Counter", ConstructKind::Impl))),
                ("method", Some(("read", ConstructKind::Method))),
                ("binding", None), // `let v = self.n;`
                ("statement", None), // `v`
                ("value", Some(("LIMIT", ConstructKind::Const))),
            ]
        );
    }

    /// The index of the block called `name` with the word `label`.
    fn named(blocks: &[Block], label: &str, name: &str) -> usize {
        blocks.iter().position(|block| block.label == label && block.name == name).unwrap_or_else(|| panic!("no {label} {name}"))
    }

    #[test]
    fn cards_that_use_one_another_go_in_columns_and_the_others_in_the_loose_column() {
        let source = "use std::fmt;\nmod messages;\n\nfn main() {\n    run();\n}\n\nfn run() {\n    types();\n    special();\n}\n\nfn types() {\n    print_stats();\n}\n\nfn special() {}\n\nfn print_stats() {}\n\nstruct Loose;\n\nfn other() {\n    helper();\n}\n\nfn helper() {}\n";
        let (cache, _) = prepared(source);
        let file = &cache.0[&1];
        let (blocks, layout) = (&file.blocks.0, &file.layout);
        let at = |label: &str, name: &str| layout.cards[named(blocks, label, name)];
        let f = |name: &str| at("function", name);
        let uses: Vec<(&str, &str)> = file.uses.iter().map(|&(from, to)| (blocks[from].name.as_str(), blocks[to].name.as_str())).collect();
        for pair in [("main", "run"), ("run", "types"), ("run", "special"), ("types", "print_stats"), ("other", "helper")] {
            assert!(uses.contains(&pair), "{pair:?} in {uses:?}");
        }
        // Two lanes, one under the other, under the loose column.
        assert_eq!(layout.lanes.len(), 2, "{:?}", layout.lanes);
        let (first, second) = (layout.lanes[0], layout.lanes[1]);
        assert!(first.bottom() <= second.top());
        let (module, loose) = (at("module", "messages"), at("struct", "Loose"));
        let use_well = layout.wells.last().unwrap()[0];
        assert!(use_well.contains_rect(layout.rows[0]));
        for thing in [use_well, module, loose] {
            assert!(thing.bottom() <= first.top(), "{thing:?} is above the lanes");
            assert!((thing.left() - use_well.left()).abs() < 1e-6, "the loose column is one column");
        }
        assert!(use_well.bottom() <= module.top() && module.bottom() <= loose.top(), "in source order");
        // main → run → {types, special} → print_stats, top aligned, in the first lane.
        for card in ["main", "run", "types", "special", "print_stats"] {
            assert!(first.contains_rect(f(card)), "{card} is in the first lane");
        }
        assert!(f("main").right() < f("run").left() && f("run").right() < f("types").left());
        assert_eq!(f("types").left(), f("special").left(), "one column");
        assert!(f("types").bottom() <= f("special").top(), "in source order inside the column");
        assert!(f("types").right() < f("print_stats").left());
        assert_eq!(f("main").top(), f("run").top(), "columns are aligned at the top");
        assert!(second.contains_rect(f("other")) && second.contains_rect(f("helper")));
        assert!(f("other").right() < f("helper").left());
        // The file is as wide as its widest lane.
        assert!(layout.width > MIN_SCOPE_WIDTH * 4.0, "{}", layout.width);
        assert!(layout.cards.iter().filter(|card| card.is_positive()).all(|card| card.left() >= 0.0 && card.right() <= 1.0));
    }

    #[test]
    fn uses_are_names_of_the_code_and_an_impl_uses_its_type() {
        let source = "struct Set;\n\nimpl Set {\n    fn new() -> Self {\n        Set\n    }\n}\n\nfn build() -> Set {\n    // run()\n    let s = \"run\";\n    Set::new()\n}\n\nfn run() {}\n\nmod tests;\n\nfn t() {\n    tests::x();\n}\n";
        let (cache, _) = prepared(source);
        let file = &cache.0[&1];
        let blocks = &file.blocks.0;
        let (set, imp, build, run, t) =
            (named(blocks, "struct", "Set"), named(blocks, "impl", "Set"), named(blocks, "function", "build"), named(blocks, "function", "run"), named(blocks, "function", "t"));
        assert!(file.uses.contains(&(imp, set)), "an impl uses its type: {:?}", file.uses);
        assert!(file.uses.contains(&(build, set)), "a name of a type is a use of the struct, not of its impl");
        assert!(file.uses.contains(&(build, imp)), "a method only one impl has is a use of that impl");
        assert!(!file.uses.iter().any(|&(from, to)| from == build && to == run), "a comment and a string are not uses");
        assert!(!file.uses.iter().any(|&(from, _)| from == t), "a module is not used: it stays with the loose things");
        assert!(file.uses.iter().all(|(from, to)| from != to));
    }

    #[test]
    fn a_cycle_still_places_every_card_and_the_layout_is_the_same_every_time() {
        let source = "fn a() {\n    b();\n}\n\nfn b() {\n    a();\n}\n";
        let (cache, node) = prepared(source);
        let file = &cache.0[&1];
        let layout = &file.layout;
        let (a, b) = (named(&file.blocks.0, "function", "a"), named(&file.blocks.0, "function", "b"));
        assert!(layout.cards[a].is_positive() && layout.cards[b].is_positive());
        assert!(layout.cards[a].right() < layout.cards[b].left(), "the first in source order is on the left");
        let again = CardLayout::flow(&file.blocks.0, &file.uses, &node, 7.0);
        assert_eq!((again.cards.clone(), again.rows.clone(), again.width, again.height), (layout.cards.clone(), layout.rows.clone(), layout.width, layout.height));
    }

    #[test]
    fn the_cards_inside_a_container_are_stacked_inside_it() {
        let wide = "x".repeat(90);
        let source = format!("impl S {{\n    fn f(&self) {{\n        let a = \"{wide}\";\n    }}\n\n    fn g(&self) {{}}\n}}\n");
        let node = rust_node(&source);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = code(&blocks, &node);
        let at = |name: &str| layout.cards[blocks.0.iter().position(|block| block.name == name).unwrap()];
        let (outer, f, g) = (layout.cards[0], at("f"), at("g"));
        assert!(outer.left() >= 0.0 && outer.right() <= 1.0, "the impl is inside the file");
        for inner in [f, g] {
            assert!(outer.contains_rect(inner), "{outer:?} holds {inner:?}");
            assert!(inner.left() > outer.left() && inner.right() < outer.right(), "inset");
        }
        // `f` is as wide as its long line; `g` goes under it at its own width.
        assert!(g.top() >= f.bottom() && g.width() < f.width() && g.left() == f.left());
        assert!(layout.width * f.width() > 90.0 * 7.0, "a card is as wide as its code");
    }

    #[test]
    fn a_very_long_line_counts_only_up_to_the_cap_and_is_cut_by_its_row() {
        // fd's main.rs: a table of colours on one line of 2,950 characters.
        let long = "x".repeat(3000);
        let source = format!("const COLORS: &str = \"\n{long}\n\";\n\nfn main() {{\n    run();\n}}\n\nfn run() {{}}\n");
        let (cache, _) = prepared(&source);
        let layout = &cache.0[&1].layout;
        let cap = MAX_LINE_CHARS as f32 * 7.0;
        assert!(layout.width < cap * 2.0, "the file is not as wide as the line: {}", layout.width);
        let row = layout.rows[1];
        assert!(row.width() * layout.width <= cap + CARD_INSET * 6.0, "the long line's row is as wide as the cap allows: {}", row.width() * layout.width);
    }

    #[test]
    fn module_draws_the_code_layout() {
        let (cache, _) = prepared("fn a() {\n    b();\n}\nfn b() {}\n");
        let file = &cache.0[&1];
        assert!(std::ptr::eq(file.layout(CanvasMode::Module), file.layout(CanvasMode::Code)));
    }

    /// Every tile the semantic canvas draws for a declaration has a construct
    /// in the model, on the same line and with the same word: the canvas and
    /// the model read the same declarations.
    #[test]
    fn every_declared_block_has_a_construct_on_its_line() {
        use crate::analysis::scopes::extract;

        let rust = "use a::b;\n/// Doc.\n#[derive(Debug)]\npub struct S {\n    x: u8,\n}\n\nimpl S {\n    pub fn f(&self) -> u8 {\n        let y = 1;\n        y\n    }\n    const N: u8 = 2;\n}\n\ntrait T {\n    fn g(&self);\n}\n\nenum E {\n    A,\n    B { z: u8 },\n}\n\nmod m {\n    pub fn h() {}\n}\n\ntype Alias = u8;\nconst C: u8 = 3;\nstatic D: u8 = 4;\n";
        let ts = "export class A {\n  x = 1;\n  m(): void {}\n}\nexport interface I { p: string }\nexport const f = () => {\n  return 1;\n};\nenum K { P }\ntype Q = string;\n";
        let py = "class A:\n    def m(self):\n        pass\n\ndef f():\n    pass\n";
        for (path, source) in [("lib.rs", rust), ("a.ts", ts), ("a.py", py)] {
            let blocks = FileBlocks::parse(Path::new(path), source);
            let constructs = extract(Path::new(path), source);
            let mut declared = 0;
            for block in blocks.0.iter().filter(|b| b.kind != BlockKind::Statement) {
                declared += 1;
                fn word(label: &'static str) -> &'static str {
                    if matches!(label, "const" | "static") { "value" } else { label }
                }
                assert!(
                    constructs.iter().any(|c| c.decl_line == block.start
                        && c.parent.is_some()
                        && word(c.kind.label()) == block.label),
                    "{path}: no construct for {} `{}` on line {}",
                    block.label,
                    block.name,
                    block.start
                );
            }
            assert!(declared >= 3, "{path}: the fixture should declare something");
        }
    }

    #[test]
    fn rust_impl_contains_method_and_statements_at_original_lines() {
        let blocks = FileBlocks::parse(
            Path::new("lib.rs"),
            "impl Counter {\n    fn count(&self) -> usize {\n        let n = 1;\n        if n > 0 {\n            return n;\n        }\n        0\n    }\n}\n",
        );
        let b = &blocks.0;
        assert_eq!(
            (b[0].kind, b[0].name.as_str(), b[0].depth),
            (BlockKind::Type, "Counter", 0)
        );
        assert_eq!(
            (b[1].kind, b[1].name.as_str(), b[1].start, b[1].end),
            (BlockKind::Callable, "count", 1, 7)
        );
        assert_eq!(
            (b[2].kind, b[2].start, b[2].depth),
            (BlockKind::Statement, 2, 2)
        );
        assert!(b.iter().any(|entry| entry.start == 4 && entry.depth == 3));
    }

    #[test]
    fn typescript_exports_and_class_members_are_scopes_but_call_arguments_are_not() {
        let blocks = FileBlocks::parse(
            Path::new("example.ts"),
            "export class Repos {\n    private total = 0;\n    async update() {\n        await fetch('data');\n    }\n}\nexport const format = (n: number) => {\n    return `${n}`;\n};\n",
        );
        let b = &blocks.0;
        assert_eq!(
            b.iter().map(|s| s.kind).collect::<Vec<_>>(),
            [
                BlockKind::Type,
                BlockKind::Value,
                BlockKind::Callable,
                BlockKind::Statement,
                BlockKind::Callable,
                BlockKind::Statement,
            ]
        );
        assert_eq!(
            (b[2].name.as_str(), b[2].depth, b[2].start),
            ("update", 1, 2)
        );
        assert_eq!((b[4].name.as_str(), b[4].start), ("format", 6));
        assert!(
            FileBlocks::parse(Path::new("notes.txt"), "not code")
                .0
                .is_empty()
        );
    }
}
