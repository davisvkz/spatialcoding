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
use crate::nodes::file_node::FileNode;
use crate::nodes::selection::SelectedSymbol;

/// How the canvas presents the code. `Classic` is the plain canvas; the other
/// four are the semantic detail levels. The level is chosen on its own (the
/// toolbar, `G` and `Shift+G`, the command) and does not follow the camera
/// zoom: zooming changes how big things are, not what is drawn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CanvasMode {
    #[default]
    Classic,
    Architecture,
    Package,
    Module,
    Code,
}

impl CanvasMode {
    const PACKAGE_MIN: f32 = 0.10;
    const MODULE_MIN: f32 = 0.28;
    const CODE_MIN: f32 = 0.75;

    pub const LEVELS: [(Self, &str); 4] = [
        (Self::Architecture, "Architecture"),
        (Self::Package, "Package"),
        (Self::Module, "Module"),
        (Self::Code, "Code"),
    ];

    pub fn is_overview(self) -> bool {
        matches!(self, Self::Architecture | Self::Package)
    }

    /// The level whose preset zoom is nearest to `zoom`: where to start when
    /// the semantic levels are turned on, so nothing jumps. Never `Classic`.
    pub fn for_zoom(zoom: f32) -> Self {
        if zoom >= Self::CODE_MIN {
            Self::Code
        } else if zoom >= Self::MODULE_MIN {
            Self::Module
        } else if zoom >= Self::PACKAGE_MIN {
            Self::Package
        } else {
            Self::Architecture
        }
    }

    /// The zoom a level is shown at when it is chosen.
    pub fn preset_zoom(self) -> Option<f32> {
        Some(match self {
            Self::Classic => return None,
            Self::Architecture => 0.08,
            Self::Package => 0.20,
            Self::Module => 0.65,
            Self::Code => crate::nodes::lod::MAX_ZOOM,
        })
    }

    /// The next level with more detail; `None` at `Code` and at `Classic`.
    pub fn more_detail(self) -> Option<Self> {
        match self {
            Self::Architecture => Some(Self::Package),
            Self::Package => Some(Self::Module),
            Self::Module => Some(Self::Code),
            _ => None,
        }
    }

    /// The next level with less detail; `None` at `Architecture` and at `Classic`.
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
            Self::Classic => "classic",
            Self::Architecture => "architecture",
            Self::Package => "package",
            Self::Module => "module",
            Self::Code => "code",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Classic, Self::Architecture, Self::Package, Self::Module, Self::Code]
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

/// Where the cards of a file are, for one level. Horizontal coordinates are
/// fractions of the file width; vertical coordinates count rows of the file
/// from its first line (cards side by side share rows).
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
    /// Rows from the first to the end of the last: the lines plus the
    /// titles and the padding of the cards.
    height: f32,
}

/// What a level makes of a card: how wide its content is and how much room
/// a line of code takes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Measure {
    /// The code is drawn: a card is as wide as its widest line and a line
    /// takes a row.
    Code,
    /// Only titles are drawn: a card is as wide as its title and a line of
    /// code takes this fraction of a row, in the bar that stands for it.
    Module(f32),
}

impl Measure {
    fn line_rows(self) -> f32 {
        match self {
            Measure::Code => 1.0,
            Measure::Module(rows) => rows,
        }
    }

    /// World pixels a character of a title's name and of its small print
    /// take. At Module the title is drawn larger for its place on the screen.
    fn title_advance(self) -> (f32, f32) {
        match self {
            Measure::Code => (7.0, 5.9),
            Measure::Module(_) => (7.7, 8.4),
        }
    }
}

/// The least and the most of a row a line of code takes at Module.
const MODULE_LINE_ROWS: std::ops::RangeInclusive<f32> = 0.1..=1.0;
/// World pixels between two cards side by side.
const CARD_GAP_X: f32 = 6.0;

struct Packing<'a> {
    blocks: &'a [Block],
    children: Vec<Vec<usize>>,
    blank: Vec<bool>,
    /// The width each card asks for, in world pixels: its own content or its
    /// children in one row, whichever is wider.
    natural: Vec<f32>,
    file_width: f32,
    measure: Measure,
}

impl CardLayout {
    /// The Code level: each card as wide as its code.
    fn code(blocks: &[Block], node: &FileNode, file_width: f32, char_width: f32) -> Self {
        Self::new(blocks, node, file_width, char_width, Measure::Code)
    }

    /// The Module level: the same packing with cards as wide as their
    /// titles. A line of code takes a fraction of a row, the same for the
    /// whole file and as large as fits in `rows`, the height of the Code
    /// layout: the bar of a card says how long its code is, and the map
    /// fills the box the file has at every level.
    fn module(blocks: &[Block], node: &FileNode, file_width: f32, char_width: f32, rows: f32) -> Self {
        let at = |line_rows: f32| Self::new(blocks, node, file_width, char_width, Measure::Module(line_rows));
        let (mut low, mut high) = (*MODULE_LINE_ROWS.start(), *MODULE_LINE_ROWS.end());
        let tallest = at(high);
        if tallest.height <= rows {
            return tallest;
        }
        let mut best = at(low);
        for _ in 0..8 {
            let middle = (low + high) * 0.5;
            let layout = at(middle);
            if layout.height <= rows {
                (low, best) = (middle, layout);
            } else {
                high = middle;
            }
        }
        best
    }

    fn new(blocks: &[Block], node: &FileNode, file_width: f32, char_width: f32, measure: Measure) -> Self {
        let n = node.code_lines();
        let lines: Vec<_> = node.content.lines().take(n).collect();
        let children = scope_children(blocks, n);
        let widths: Vec<f32> = (0..n)
            .map(|i| lines.get(i).map_or(0.0, |s| s.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>() as f32 * char_width))
            .collect();
        let natural = natural_widths(blocks, &children, &widths, measure);
        let packing = Packing {
            blocks,
            children,
            blank: (0..n).map(|i| lines.get(i).is_none_or(|s| s.trim().is_empty())).collect(),
            natural,
            file_width,
            measure,
        };
        let mut layout = Self {
            cards: vec![Rect::NOTHING; blocks.len()],
            rows: vec![Rect::NOTHING; n],
            wells: vec![Vec::new(); blocks.len() + 1],
            height: 0.0,
        };
        layout.height = packing.place(&mut layout, blocks.len(), 0..n, 0.0..1.0, 0.0);
        layout
    }
}

/// The width each card asks for, from the leaves up. A leaf is as wide as
/// its title or, where code is drawn, its widest line; a container as wide
/// as its own content or its children side by side. Never under
/// `MIN_SCOPE_WIDTH`; a const or a static takes the width it is given.
fn natural_widths(blocks: &[Block], children: &[Vec<usize>], widths: &[f32], measure: Measure) -> Vec<f32> {
    let (name_advance, small_advance) = measure.title_advance();
    let mut natural = vec![0.0_f32; blocks.len()];
    // A block comes before the blocks inside it, so the reverse order is leaves first.
    for (index, block) in blocks.iter().enumerate().rev() {
        if block.kind == BlockKind::Statement {
            continue;
        }
        if block.anon {
            natural[index] = f32::INFINITY;
            continue;
        }
        // The icon and the padding, then the name over the kind, the note and the visibility.
        let small = block.label.len() + 14;
        let title = 38.0 + (block.name.chars().count() as f32 * name_advance).max(small as f32 * small_advance);
        let kids = &children[index];
        let side_by_side = kids.iter().map(|&kid| if natural[kid].is_finite() { natural[kid] } else { MIN_SCOPE_WIDTH }).sum::<f32>()
            + CARD_GAP_X * kids.len().saturating_sub(1) as f32;
        let own = match measure {
            Measure::Module(_) => 0.0,
            Measure::Code => {
                // The lines of the block that are in none of its cards.
                let mut widest = 0.0_f32;
                let mut line = block.lead;
                for &kid in kids {
                    let kid = &blocks[kid];
                    widest = (line..kid.lead.min(widths.len())).map(|at| widths[at]).fold(widest, f32::max);
                    line = line.max(kid.end + 1);
                }
                widest = (line..(block.end + 1).min(widths.len())).map(|at| widths[at]).fold(widest, f32::max);
                // The text starts a little inside its well.
                widest + CARD_INSET * 2.0
            }
        };
        natural[index] = (title.max(own).max(side_by_side) + CARD_INSET * 2.0).max(MIN_SCOPE_WIDTH);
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
    /// The row of cards being filled: where the next card goes and the
    /// lowest bottom so far.
    row: Option<(f32, f32)>,
}

impl Packing<'_> {
    /// Fill a parent in source order. A card has its title on top and its
    /// wells and children inset. The cards inside it go in rows that wrap,
    /// each at its own width; a run of the parent's own lines between two of
    /// them ends the row. Statements are plain rows: they are not cards here.
    fn place(
        &self,
        layout: &mut CardLayout,
        parent: usize,
        lines: std::ops::Range<usize>,
        x: std::ops::Range<f32>,
        top: f32,
    ) -> f32 {
        let block = self.blocks.get(parent);
        let anon = block.is_some_and(|block| block.anon);
        let width = x.end - x.start;
        let (inner, y) = match block {
            // A const is its well: no title and no inset.
            Some(_) if anon => (x.clone(), top),
            Some(_) => {
                let pad = (CARD_INSET / self.file_width).min(width * 0.04);
                (x.start + pad..x.end - pad, top + TITLE_ROWS)
            }
            None => {
                let pad = (CARD_INSET * 0.75 / self.file_width).min(width * 0.03);
                (x.start + pad..x.end - pad, top)
            }
        };
        let mut flow = Flow {
            owner: parent,
            x: inner.clone(),
            y,
            placed: false,
            collapse: block.is_none_or(|block| block.kind == BlockKind::Type),
            row: None,
        };
        let inner_width = inner.end - inner.start;
        let gap = (CARD_GAP_X / self.file_width).min(inner_width * 0.03);
        let mut source = lines.start;
        // Do not compete with the owner's first line or duplicate a line
        // touched by two same-line declarations.
        for (child, lead) in self.complete_children(parent, lines.clone()) {
            self.place_rows(layout, &mut flow, source..lead);
            let end = (self.blocks[child].end + 1).min(lines.end);
            let wanted = (self.natural[child] / self.file_width).min(inner_width);
            // The card goes beside the last one when it fits, else under the row.
            let at = match flow.row {
                Some((at, _)) if at + wanted <= inner.end + 1e-4 => at,
                _ => {
                    flow.end_row();
                    if flow.placed {
                        flow.y += CARD_GAP_ROWS;
                    }
                    inner.start
                }
            };
            let bottom = self.place(layout, child, lead..end, at..at + wanted, flow.y);
            let lowest = flow.row.map_or(bottom, |(_, lowest)| lowest.max(bottom));
            flow.row = Some((at + wanted + gap, lowest));
            source = end;
        }
        self.place_rows(layout, &mut flow, source..lines.end);
        flow.end_row();
        let mut y = flow.y;
        if block.is_some() {
            if !anon {
                y += CARD_PAD_ROWS;
            }
            layout.cards[parent] = Rect::from_min_max(Pos2::new(x.start, top), Pos2::new(x.end, y));
        }
        y
    }

    /// Gives `lines` their rows in the card being filled and records the
    /// wells they make. Blank lines at either end of the run take no room;
    /// between lines of code they do the same in the file and in a container,
    /// where they also end a well, and keep their row inside a function.
    /// A run with a line of code in it goes under the row of cards before it.
    fn place_rows(&self, layout: &mut CardLayout, flow: &mut Flow, lines: std::ops::Range<usize>) {
        let is_blank = |line: usize| self.blank.get(line).copied().unwrap_or(true);
        let first = lines.clone().find(|&line| !is_blank(line));
        let last = lines.clone().rev().find(|&line| !is_blank(line));
        if first.is_some() {
            flow.end_row();
        }
        let (line_rows, pad) = (self.measure.line_rows(), WELL_PAD_ROWS * self.measure.line_rows().max(0.5));
        let mut well_top: Option<f32> = None;
        for line in lines {
            let inside = first.is_some_and(|first| line >= first) && last.is_some_and(|last| line <= last);
            if !inside || (flow.collapse && is_blank(line)) {
                if let Some(top) = well_top.take() {
                    flow.close_well(layout, top, pad);
                }
                // Under the row of cards being filled, where the next line of code would go.
                let y = flow.row.map_or(flow.y, |(_, lowest)| lowest);
                layout.rows[line] = Rect::from_min_max(Pos2::new(flow.x.start, y), Pos2::new(flow.x.end, y));
                continue;
            }
            if well_top.is_none() {
                if flow.placed {
                    flow.y += CARD_GAP_ROWS;
                }
                well_top = Some(flow.y);
                flow.y += pad;
            }
            layout.rows[line] = Rect::from_min_max(Pos2::new(flow.x.start, flow.y), Pos2::new(flow.x.end, flow.y + line_rows));
            flow.y += line_rows;
        }
        if let Some(top) = well_top {
            flow.close_well(layout, top, pad);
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
    fn close_well(&mut self, layout: &mut CardLayout, top: f32, pad: f32) {
        self.y += pad;
        layout.wells[self.owner].push(Rect::from_min_max(Pos2::new(self.x.start, top), Pos2::new(self.x.end, self.y)));
        self.placed = true;
    }

    /// Ends the row of cards being filled: what comes next goes under it.
    fn end_row(&mut self) {
        if let Some((_, lowest)) = self.row.take() {
            self.y = lowest;
            self.placed = true;
        }
    }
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
    lines: usize,
    /// The Module map: the same packing as `code` with cards as wide as
    /// their titles and bars for the code.
    module: CardLayout,
    code: CardLayout,
    code_metrics: (f32, f32),
}

impl CachedFile {
    /// Where the cards are at a level: the Module map, or the Code layout
    /// for every other.
    fn layout(&self, mode: CanvasMode) -> &CardLayout {
        if mode == CanvasMode::Module { &self.module } else { &self.code }
    }

    fn new(node: &FileNode, width: f32, char_width: f32) -> Self {
        // One parse for the blocks and the constructs: it is most of the cost.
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
        let code = CardLayout::code(&blocks.0, node, width, char_width);
        Self {
            owners,
            notes,
            constructs,
            hash: node.content_hash,
            lines: node.code_lines(),
            module: CardLayout::module(&blocks.0, node, width, char_width, code.height),
            code,
            code_metrics: (width, char_width),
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
    pub fn prepare_all<'a>(&mut self, nodes: impl IntoIterator<Item = &'a FileNode>, width: f32, char_width: f32) {
        use rayon::prelude::*;
        let (new, known): (Vec<&FileNode>, Vec<&FileNode>) =
            nodes.into_iter().partition(|node| self.0.get(&node.id).is_none_or(|entry| entry.hash != node.content_hash));
        if !new.is_empty() {
            let _span = tracing::debug_span!("semantic blocks", files = new.len()).entered();
            let built: Vec<(u64, CachedFile)> = new.par_iter().map(|node| (node.id, CachedFile::new(node, width, char_width))).collect();
            self.0.extend(built);
        }
        for node in known {
            self.prepare(node, width, char_width);
        }
    }

    pub fn prepare(&mut self, node: &FileNode, width: f32, char_width: f32) {
        let entry = self
            .0
            .entry(node.id)
            .or_insert_with(|| CachedFile::new(node, width, char_width));
        if entry.hash != node.content_hash {
            *entry = CachedFile::new(node, width, char_width);
        } else if entry.lines != node.code_lines() || entry.code_metrics != (width, char_width) {
            entry.lines = node.code_lines();
            entry.code = CardLayout::code(&entry.blocks.0, node, width, char_width);
            entry.module = CardLayout::module(&entry.blocks.0, node, width, char_width, entry.code.height);
            entry.code_metrics = (width, char_width);
        }
    }

    /// The construct the model has for the `index`-th block of a file.
    pub fn construct_of(&self, id: u64, index: usize) -> Option<&Construct> {
        let file = self.0.get(&id)?;
        file.constructs.get((*file.owners.get(index)?)?)
    }

    /// The cards of a file as the Module level places them, each with its
    /// hue and how many cards it is inside, then the wells of the file (its
    /// lines that are in no card) and the rows of its body: what the ghosts
    /// of the Package level are made from. `None` until the file has been
    /// prepared, and for a file without cards.
    pub fn module_shapes(&self, id: u64) -> Option<(Vec<CardShape>, &[Rect], f32)> {
        let file = self.0.get(&id).filter(|_| self.has_blocks(id))?;
        let blocks = &file.blocks.0;
        // A card is one deeper than the nearest card it is inside.
        let mut inside: Vec<(usize, usize)> = Vec::new();
        let mut shapes = Vec::new();
        for (index, (block, rect)) in blocks.iter().zip(&file.module.cards).enumerate() {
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
        let wells = file.module.wells.last().map_or(&[][..], Vec::as_slice);
        Some((shapes, wells, file.code.height.max(file.module.height)))
    }

    /// Rows a prepared file is taller by at the semantic levels than its
    /// source lines: what the titles and the padding of its cards and wells
    /// add, less the blank lines that take no room. Never negative, and
    /// nothing for a file without cards, which is drawn as its source.
    pub fn extra_rows(&self, id: u64) -> f32 {
        if !self.has_blocks(id) {
            return 0.0;
        }
        self.0.get(&id).map_or(0.0, |file| (file.code.height - file.lines as f32).max(0.0))
    }

    pub fn has_blocks(&self, id: u64) -> bool {
        self.0
            .get(&id)
            .is_some_and(|file| file.code.cards.iter().any(|rect| rect.is_positive()))
    }

    pub fn code_rows(&self, id: u64, mode: CanvasMode) -> Option<&[Rect]> {
        (mode == CanvasMode::Code && self.has_blocks(id))
            .then(|| self.0.get(&id).map(|file| file.code.rows.as_slice()))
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
            .zip(&file.module.cards)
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
        // The lines of the file that are in no card: its own wells.
        let neutral = scope_palette(Hue::File);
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
    let name_size = (if code { 12.5 } else { 11.0 } * area.zoom).max(MIN_LABEL_PX);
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
    use super::{BlockKind, CanvasMode, CardLayout, ConstructKind, FileBlocks, SemanticCache, TITLE_ROWS, WELL_PAD_ROWS, link_blocks};
    use crate::ui::tokens::MIN_SCOPE_WIDTH;
    use std::path::Path;

    fn rust_node(source: &str) -> crate::nodes::file_node::FileNode {
        crate::nodes::file_node::FileNode::new(1, "lib.rs".into(), source.into(), egui::Pos2::ZERO)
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
            one_by_one.prepare(node, 400.0, 7.0);
        }
        at_once.prepare_all(&nodes[..2], 400.0, 7.0);
        at_once.prepare_all(&nodes, 400.0, 7.0);
        for node in &nodes {
            assert_eq!(at_once.extra_rows(node.id), one_by_one.extra_rows(node.id), "{}", node.path.display());
            assert_eq!(at_once.has_blocks(node.id), one_by_one.has_blocks(node.id));
        }
        assert!(at_once.extra_rows(1) > 0.0, "the impl is a card with a title");
    }

    #[test]
    fn a_card_has_a_title_above_its_first_line_and_holds_the_cards_inside_it() {
        let node = rust_node("impl Counter {\n    fn count(&self) -> usize {\n        let n = 1;\n        n\n    }\n}\n");
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = CardLayout::code(&blocks.0, &node, 700.0, 7.0);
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
        let layout = CardLayout::code(&blocks.0, &node, 700.0, 7.0);
        let module = CardLayout::module(&blocks.0, &node, 700.0, 7.0, layout.height);
        for (index, block) in blocks.0.iter().enumerate() {
            let is_card = block.kind != BlockKind::Statement;
            assert_eq!(layout.cards[index].is_positive(), is_card, "{} at Code", block.label);
            assert_eq!(module.cards[index].is_positive(), is_card, "{} at Module", block.label);
        }
        // Its lines are as wide as the function's other rows.
        assert_eq!(layout.rows[1].left(), layout.rows[0].left());
        assert_eq!(layout.rows[3].left(), layout.rows[0].left());
    }

    #[test]
    fn a_file_is_taller_by_what_its_cards_add_and_a_file_without_cards_is_not() {
        let mut cache = SemanticCache::default();
        let cards = rust_node("pub struct S {\n    n: u8,\n}\n");
        cache.prepare(&cards, 700.0, 7.0);
        assert!(cache.extra_rows(1) >= TITLE_ROWS * 2.0, "{}", cache.extra_rows(1));
        let mut plain = crate::nodes::file_node::FileNode::new(2, "notes.txt".into(), "one\ntwo\n".into(), egui::Pos2::ZERO);
        cache.prepare(&plain, 700.0, 7.0);
        assert_eq!(cache.extra_rows(2), 0.0);
        assert_eq!(cache.extra_rows(3), 0.0, "a file that was not read");
        // The node is drawn taller only while a level is on; a layout keeps
        // the same room for it either way.
        plain.extra_rows = 4.0;
        let classic = plain.size(700.0, 11.0);
        assert_eq!(plain.slot_size(700.0, 11.0).y - classic.y, 4.0 * crate::nodes::file_node::line_height(11.0));
        plain.titled = true;
        assert_eq!(plain.size(700.0, 11.0), plain.slot_size(700.0, 11.0));
    }

    #[test]
    fn code_layout_keeps_source_rows_unique_and_stacks_when_narrow() {
        let source = "class Example {\n  first() {\n    return 1;\n  }\n\n  second() {\n    return 2;\n  }\n}\n";
        let node = crate::nodes::file_node::FileNode::new(
            1,
            "example.ts".into(),
            source.into(),
            egui::Pos2::ZERO,
        );
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let wide = CardLayout::code(&blocks.0, &node, 700.0, 7.0);
        let narrow = CardLayout::code(&blocks.0, &node, 400.0, 7.0);
        assert_eq!(wide.rows.len(), node.line_count);
        // Every line has a row; the blank line between the two methods has no height.
        assert!(wide.rows.iter().enumerate().all(|(line, row)| row.is_positive() == (line != 4)), "{:?}", wide.rows);
        assert!(wide.rows[2].right() < wide.rows[6].left());
        assert_eq!(wide.rows[2].top(), wide.rows[6].top());
        assert_eq!(narrow.rows[2].left(), narrow.rows[6].left());
        assert!(narrow.rows[2].top() < narrow.rows[6].top());
    }

    /// The Code layout of a Rust file as the cache builds it, with the
    /// blocks it is for.
    fn prepared(source: &str) -> (SemanticCache, crate::nodes::file_node::FileNode) {
        prepared_at(source, 700.0)
    }

    fn prepared_at(source: &str, width: f32) -> (SemanticCache, crate::nodes::file_node::FileNode) {
        let node = rust_node(source);
        let mut cache = SemanticCache::default();
        cache.prepare(&node, width, 7.0);
        (cache, node)
    }

    #[test]
    fn a_long_file_cut_short_has_cards_only_for_the_lines_it_shows() {
        let source = "class Counter {\n  read() {}\n  reset() {}\n}\nfunction after() {}\n";
        let mut node = crate::nodes::file_node::FileNode::new(1, "example.ts".into(), source.into(), egui::Pos2::ZERO);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let all = CardLayout::code(&blocks.0, &node, 700.0, 7.0);
        assert!(all.cards.iter().all(|card| card.is_positive()));
        (node.collapsed, node.shown_lines) = (true, 2);
        for layout in [CardLayout::code(&blocks.0, &node, 700.0, 7.0), CardLayout::module(&blocks.0, &node, 700.0, 7.0, all.height)] {
            assert!(layout.cards[1].is_positive(), "`read` is on a line that is shown");
            assert!(!layout.cards[2].is_positive() && !layout.cards[3].is_positive());
        }
    }

    #[test]
    fn a_card_starts_at_its_doc_comments_and_attributes() {
        let source = "use std::fmt;\n\n/// A set.\n#[derive(Debug)]\npub struct Set {\n    n: u8,\n}\n";
        let (cache, _) = prepared(source);
        let file = &cache.0[&1];
        let (blocks, layout) = (&file.blocks.0, &file.code);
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
        let layout = &cache.0[&1].code;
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
        // Narrow, so the two functions are one under the other.
        let (cache, _) = prepared_at(source, 400.0);
        let layout = &cache.0[&1].code;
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
        let (blocks, layout) = (&file.blocks.0, &file.code);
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
            body_rows: node.line_count as f32 + cache.extra_rows(1),
            zoom: 1.0,
            mode: CanvasMode::Module,
        };
        assert!(cache.tile_for_line(1, 1, &area).is_some());
        assert_eq!(cache.tile_for_line(1, 0, &area), cache.tile_for_line(1, 1, &area), "the doc comment is part of the card");
    }

    #[test]
    fn levels_start_where_the_zoom_is_and_step_one_at_a_time() {
        use CanvasMode::*;
        for (zoom, level) in [
            (0.099, Architecture),
            (0.10, Package),
            (0.279, Package),
            (0.28, Module),
            (0.749, Module),
            (0.75, Code),
            (1.0, Code),
        ] {
            assert_eq!(CanvasMode::for_zoom(zoom), level);
        }
        for (level, _) in CanvasMode::LEVELS {
            assert_eq!(CanvasMode::for_zoom(level.preset_zoom().unwrap()), level);
        }
        assert_eq!(Architecture.more_detail(), Some(Package));
        assert_eq!(Package.more_detail(), Some(Module));
        assert_eq!(Module.more_detail(), Some(Code));
        assert_eq!(Code.more_detail(), None);
        assert_eq!(Code.less_detail(), Some(Module));
        assert_eq!(Architecture.less_detail(), None);
        assert_eq!((Classic.more_detail(), Classic.less_detail()), (None, None));
    }

    #[test]
    fn a_level_is_named_for_commands_and_queries() {
        for level in [CanvasMode::Classic, CanvasMode::Architecture, CanvasMode::Package, CanvasMode::Module, CanvasMode::Code] {
            assert_eq!(CanvasMode::from_name(level.name()), Some(level));
        }
        assert_eq!(CanvasMode::from_name("MODULE"), Some(CanvasMode::Module));
        assert_eq!(CanvasMode::from_name("zoomed"), None);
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

    #[test]
    fn cards_flow_in_rows_at_their_own_width_and_wrap() {
        let source = "fn a() {}\n\nfn b() {}\n\nfn c() {}\n\nfn d() {}\n\nfn long() { let text = \"a line that is a good deal wider than the least width of a card\"; }\n";
        let node = rust_node(source);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let layout = CardLayout::code(&blocks.0, &node, 800.0, 7.0);
        let cards: Vec<_> = blocks.0.iter().zip(&layout.cards).filter(|(block, _)| block.label == "function").map(|(_, card)| *card).collect();
        let [a, b, c, d, long] = cards[..] else { panic!("five functions: {cards:?}") };
        // Three short functions fit side by side at the least width; the fourth wraps under the first.
        let least = MIN_SCOPE_WIDTH / 800.0;
        for card in [a, b, c, d] {
            assert!((card.width() - least).abs() < 1e-4, "a short card is not stretched: {card:?}");
        }
        assert!(a.right() < b.left() && b.right() < c.left(), "{a:?} {b:?} {c:?}");
        assert_eq!((a.top(), b.top()), (b.top(), c.top()), "a row is aligned at the top");
        assert!(d.top() >= a.bottom() && d.left() == a.left(), "the fourth wraps: {d:?}");
        // A card with a long line is as wide as its code, and goes on a row of its own.
        assert!(long.width() > least * 2.0 && long.top() >= d.bottom(), "{long:?}");
        assert!(long.right() <= 1.0);
    }

    #[test]
    fn a_card_is_never_wider_than_its_parent() {
        let wide = "x".repeat(300);
        let source = format!("impl S {{\n    fn f(&self) {{\n        let a = \"{wide}\";\n    }}\n\n    fn g(&self) {{}}\n}}\n");
        let node = rust_node(&source);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        for width in [400.0, 700.0, 1200.0] {
            let layout = CardLayout::code(&blocks.0, &node, width, 7.0);
            let at = |name: &str| layout.cards[blocks.0.iter().position(|block| block.name == name).unwrap()];
            let (outer, f, g) = (layout.cards[0], at("f"), at("g"));
            assert!(outer.left() >= 0.0 && outer.right() <= 1.0, "{width}: the impl is inside the file");
            for inner in [f, g] {
                assert!(outer.contains_rect(inner), "{width}: {outer:?} holds {inner:?}");
                assert!(inner.left() > outer.left() && inner.right() < outer.right(), "{width}: inset");
            }
            // `f` takes all the width its parent has; `g` goes under it at its own.
            assert!(g.top() >= f.bottom() && g.width() < f.width());
        }
    }

    #[test]
    fn module_cards_use_the_same_packing_without_code_widths() {
        // Two methods too wide to share a row at Code.
        let body = "let total = first_argument + second_argument + third_argument + fourth_argument;";
        let source = format!("impl S {{\n    fn read(&self) {{\n        {body}\n        {body}\n    }}\n\n    fn reset(&self) {{\n        {body}\n    }}\n}}\n\nfn after() {{}}\n");
        let node = rust_node(&source);
        let blocks = FileBlocks::parse(&node.path, &node.content);
        let code = CardLayout::code(&blocks.0, &node, 700.0, 7.0);
        let module = CardLayout::module(&blocks.0, &node, 700.0, 7.0, code.height);
        let cards = |layout: &CardLayout| {
            let at = |name: &str| layout.cards[blocks.0.iter().position(|block| block.name == name).unwrap()];
            (layout.cards[0], at("read"), at("reset"), at("after"))
        };
        let (_, read, reset, _) = cards(&code);
        assert!(reset.top() >= read.bottom(), "at Code the two methods are one under the other");
        let (outer, read, reset, after) = cards(&module);
        // At Module a card is as wide as its title: the two share a row inside the impl.
        assert!(outer.contains_rect(read) && outer.contains_rect(reset));
        assert!(read.right() < reset.left() && read.top() == reset.top(), "{read:?} {reset:?}");
        assert!((read.width() - MIN_SCOPE_WIDTH / 700.0).abs() < 1e-4);
        assert!(!outer.intersects(after));
        // The bar of a card says how long its code is: two lines against one.
        let bar = |name: &str| module.wells[blocks.0.iter().position(|block| block.name == name).unwrap()][0].height();
        assert!(bar("read") > bar("reset"), "{} {}", bar("read"), bar("reset"));
        // The map is never taller than the Code layout, whose box it is drawn in.
        assert!(module.height <= code.height, "{} {}", module.height, code.height);
        // A header bar and a footer bar for the impl, with its cards between.
        let wells = &module.wells[0];
        assert_eq!(wells.len(), 2);
        assert!(wells[0].bottom() <= read.top() && read.bottom() <= wells[1].top());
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
