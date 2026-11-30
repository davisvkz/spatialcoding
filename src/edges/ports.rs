//! Ports: the circles on a file node's border where its edges attach, one
//! per connected line and side, as in v2 Code Canvas. Each port also marks
//! its row with a band, colored by whether the line is an import or a symbol.

use std::collections::HashMap;

use crate::edges::edge_store::{Edge, EdgeKind, EdgeStore, EdgeVisibility};
use crate::edges::style::{EdgeStyleConfig, RelationshipType};
use crate::nodes::node_store::NodeStore;
use crate::nodes::selection::Selection;

/// What the line at a port does: loads another module, or uses/defines a symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortKind {
    Import,
    Symbol,
}

/// Which border of the node the port sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Port {
    /// 0-based code line the port marks.
    pub line: usize,
    pub side: PortSide,
    pub kind: PortKind,
    /// At least one edge through this port touches the selection.
    pub emphasized: bool,
}

/// Kind of the port at the source end of `edge`: import statements,
/// re-exports and barrels load a module; anything else uses a symbol.
fn source_kind(edge: &Edge) -> PortKind {
    if edge.relationship == RelationshipType::Imports || edge.kind != EdgeKind::Direct {
        PortKind::Import
    } else {
        PortKind::Symbol
    }
}

/// Kind of the port at the target end: a named definition is a symbol; a
/// module/document target without a name is what an import loads.
fn target_kind(edge: &Edge) -> PortKind {
    if edge.name_span.is_none() && edge.relationship == RelationshipType::Imports {
        PortKind::Import
    } else {
        PortKind::Symbol
    }
}

/// Where an edge meets a node, as in the reference: the importing line on the
/// node's right border, the exported line on the target's left border,
/// whichever way the two nodes lie (a backwards edge loops back).
pub const SOURCE_SIDE: PortSide = PortSide::Right;
pub const TARGET_SIDE: PortSide = PortSide::Left;

/// Ports of every node, from the edges `draw_edges` would draw. Edges sharing
/// a line and side share a port; an import anywhere on it makes it an import
/// port. Collapsed nodes and lines a node does not draw get none, and their
/// edges keep attaching to the header.
pub fn collect_ports(
    edges: &EdgeStore,
    nodes: &NodeStore,
    config: &EdgeStyleConfig,
    selection: &Selection,
    node_width: f32,
    font_size: f32,
) -> HashMap<u64, Vec<Port>> {
    let visibility = EdgeVisibility::new(nodes, config);
    collect_visible_ports(
        edges,
        nodes,
        config,
        selection,
        (node_width, font_size),
        &visibility,
        None,
    )
}

pub fn collect_visible_ports(
    edges: &EdgeStore,
    nodes: &NodeStore,
    config: &EdgeStyleConfig,
    selection: &Selection,
    dimensions: (f32, f32),
    visibility: &EdgeVisibility,
    only: Option<&std::collections::HashSet<u64>>,
) -> HashMap<u64, Vec<Port>> {
    // `only` names the nodes whose ports are wanted (the ones in view): an
    // edge between two others is not looked at, and an end on another node
    // is not a port here.
    let wanted = |node: u64| only.is_none_or(|only| only.contains(&node));
    // Every end of an edge that is a port, then the ends put in order: the
    // ones of a node are together, by line and side, and the ones that share
    // a port follow each other. This runs on every frame that draws code,
    // and a map from (node, line, side) to the port was most of its time.
    let mut met: Vec<(u64, usize, PortSide, PortKind, bool)> = Vec::with_capacity(edges.len() * 2);
    for edge in edges.all_edges() {
        if !wanted(edge.source_node) && !wanted(edge.target_node) {
            continue;
        }
        let (Some(src), Some(tgt)) = (
            nodes.get_file(edge.source_node),
            nodes.get_file(edge.target_node),
        ) else {
            continue;
        };
        let connected = edge.is_selected(selection);
        if !visibility.allows_endpoints(edge, config, connected, (src, tgt), dimensions) {
            continue;
        }
        let emphasized = config.emphasizes_selection() && connected;
        let ends = [
            (src, edge.source_span, SOURCE_SIDE, source_kind(edge)),
            (tgt, edge.target_span, TARGET_SIDE, target_kind(edge)),
        ];
        for (node, span, side, kind) in ends {
            if !wanted(node.id) || visibility.proxy(node.id).is_some() {
                continue;
            }
            let Some(span) = span else { continue };
            // A line cut off from a long file attaches to its marker row.
            let Some(row) = node.anchor_row(span.start) else {
                continue;
            };
            met.push((node.id, row, side, kind, emphasized));
        }
    }
    met.sort_unstable_by_key(|&(node, row, side, _, _)| (node, row, side == PortSide::Right));
    let mut out: HashMap<u64, Vec<Port>> = HashMap::new();
    let mut of_node: Option<(u64, Vec<Port>)> = None;
    for (node, row, side, kind, emphasized) in met {
        if of_node.as_ref().is_none_or(|(current, _)| *current != node)
            && let Some((done, ports)) = of_node.replace((node, Vec::new()))
        {
            out.insert(done, ports);
        }
        let ports = &mut of_node.as_mut().expect("set above").1;
        match ports.last_mut() {
            Some(port) if port.line == row && port.side == side => {
                if kind == PortKind::Import {
                    port.kind = PortKind::Import;
                }
                port.emphasized |= emphasized;
            }
            _ => ports.push(Port { line: row, side, kind, emphasized }),
        }
    }
    if let Some((done, ports)) = of_node {
        out.insert(done, ports);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::dependencies::LineSpan;
    use crate::edges::edge_store::NameSpan;

    const WIDTH: f32 = 100.0;
    const FONT: f32 = 10.0;

    fn line(n: usize) -> Option<LineSpan> {
        Some(LineSpan { start: n, end: n })
    }

    fn name(line: usize) -> Option<NameSpan> {
        Some(NameSpan {
            line,
            start_byte: 0,
            end_byte: 1,
        })
    }

    /// `a.ts` at x=0 and `b.ts` at x=500, ten lines each.
    fn two_files() -> (NodeStore, u64, u64) {
        let mut nodes = NodeStore::default();
        let content = "x\n".repeat(10);
        let a = nodes.add_file("a.ts".into(), content.clone(), egui::pos2(0.0, 0.0));
        let b = nodes.add_file("b.ts".into(), content, egui::pos2(500.0, 0.0));
        (nodes, a, b)
    }

    fn collect(
        edges: &EdgeStore,
        nodes: &NodeStore,
        selection: &Selection,
    ) -> HashMap<u64, Vec<Port>> {
        // Re-export edges are hidden by default (as in v2); these tests need them.
        let config = EdgeStyleConfig {
            show_reexport_edges: true,
            ..Default::default()
        };
        collect_ports(edges, nodes, &config, selection, WIDTH, FONT)
    }

    #[test]
    fn the_importer_port_is_on_the_right_border_and_the_exported_one_on_the_left() {
        let (nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        edges.add_spanned(a, b, Some("fn".into()), line(2), line(5), name(5));

        let ports = collect(&edges, &nodes, &Selection::default());
        assert_eq!(
            ports[&a],
            vec![Port {
                line: 2,
                side: PortSide::Right,
                kind: PortKind::Symbol,
                emphasized: false
            }]
        );
        assert_eq!(
            ports[&b],
            vec![Port {
                line: 5,
                side: PortSide::Left,
                kind: PortKind::Symbol,
                emphasized: false
            }]
        );
    }

    /// The canvas asks only for the nodes in view: each has the ports it has
    /// when every node is asked for, in order, and the others have none.
    #[test]
    fn the_ports_of_the_nodes_asked_for_are_the_ones_they_have_among_all() {
        let mut nodes = NodeStore::default();
        let content = "x\n".repeat(12);
        let ids: Vec<u64> = (0..5).map(|n| nodes.add_file(format!("f{n}.ts").into(), content.clone(), egui::pos2(n as f32 * 300.0, 0.0))).collect();
        let mut edges = EdgeStore::default();
        for (n, &from) in ids.iter().enumerate() {
            for step in [1, 2, 3] {
                let to = ids[(n + step) % ids.len()];
                // Lines repeat, so several edges share a port.
                let id = edges.add_spanned(from, to, Some("fn".into()), line((n + step) % 4), line(step * 2), name(step * 2));
                if step == 2 {
                    edges.set_relationship(id, RelationshipType::Imports);
                }
            }
        }
        let config = EdgeStyleConfig::default();
        let selection = Selection::default();
        let visibility = EdgeVisibility::new(&nodes, &config);
        let all = collect_visible_ports(&edges, &nodes, &config, &selection, (WIDTH, FONT), &visibility, None);
        assert_eq!(all.len(), 5);
        assert!(all.values().all(|ports| ports.len() >= 4 && ports.windows(2).all(|w| (w[0].line, w[0].side == PortSide::Right) < (w[1].line, w[1].side == PortSide::Right))), "by line, the left side first, none twice: {all:?}");
        let only: std::collections::HashSet<u64> = [ids[1], ids[4]].into();
        let some = collect_visible_ports(&edges, &nodes, &config, &selection, (WIDTH, FONT), &visibility, Some(&only));
        assert_eq!(some.len(), 2);
        assert_eq!((&some[&ids[1]], &some[&ids[4]]), (&all[&ids[1]], &all[&ids[4]]));
        let none = collect_visible_ports(&edges, &nodes, &config, &selection, (WIDTH, FONT), &visibility, Some(&Default::default()));
        assert!(none.is_empty());
    }

    #[test]
    fn a_backwards_edge_keeps_the_same_sides() {
        let (nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        // b imports from a: b is to the right of a, so the edge runs backwards.
        edges.add_spanned(b, a, Some("fn".into()), line(2), line(5), name(5));
        let ports = collect(&edges, &nodes, &Selection::default());
        assert_eq!(ports[&b][0].side, PortSide::Right, "importer: right border");
        assert_eq!(ports[&a][0].side, PortSide::Left, "exported: left border");
    }

    #[test]
    fn edges_from_one_line_share_a_port_and_an_import_wins() {
        let (nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        edges.add_spanned(a, b, Some("fn".into()), line(1), line(3), name(3));
        let import = edges.add_spanned(a, b, Some("fn".into()), line(1), line(7), name(7));
        edges.set_relationship(import, RelationshipType::Imports);

        let ports = collect(&edges, &nodes, &Selection::default());
        assert_eq!(ports[&a].len(), 1, "{:?}", ports[&a]);
        assert_eq!(ports[&a][0].kind, PortKind::Import);
        let targets: Vec<_> = ports[&b].iter().map(|p| (p.line, p.kind)).collect();
        assert_eq!(targets, vec![(3, PortKind::Symbol), (7, PortKind::Symbol)]);
    }

    #[test]
    fn reexports_and_module_targets_are_import_ports() {
        let (nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        edges.add_full(
            a,
            b,
            Some("fn".into()),
            None,
            line(0),
            line(4),
            name(4),
            None,
            EdgeKind::ReExport,
        );
        let module = edges.add_spanned(b, a, None, line(8), line(0), None);
        edges.set_relationship(module, RelationshipType::Imports);

        let ports = collect(&edges, &nodes, &Selection::default());
        let kind_at =
            |node: u64, line: usize| ports[&node].iter().find(|p| p.line == line).map(|p| p.kind);
        assert_eq!(kind_at(a, 0), Some(PortKind::Import), "re-export source");
        assert_eq!(
            kind_at(b, 4),
            Some(PortKind::Symbol),
            "re-exported definition"
        );
        assert_eq!(kind_at(b, 8), Some(PortKind::Import), "import statement");
        let module_edge = edges.all_edges().find(|e| e.id == module).unwrap();
        assert_eq!(target_kind(module_edge), PortKind::Import, "module target");
    }

    #[test]
    fn no_ports_for_missing_spans_hidden_edges_or_lines_past_the_file_and_cut_lines_use_the_marker()
    {
        let (mut nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        edges.add_spanned(a, b, None, None, line(20), None);
        let hidden = edges.add_spanned(a, b, None, line(1), line(1), None);
        edges.set_relationship(hidden, RelationshipType::Renders);
        let mut config = EdgeStyleConfig {
            show_all: false,
            ..Default::default()
        };
        config.relationships[RelationshipType::Renders.index()].visible = false;
        let mut selection = Selection::default();
        selection.select(a);
        assert!(collect_ports(&edges, &nodes, &config, &selection, WIDTH, FONT).is_empty());

        edges.add_spanned(a, b, None, line(2), line(2), None);
        {
            let b = nodes.get_file_mut(b).unwrap();
            b.collapsed = true;
            b.shown_lines = 1;
        }
        let ports = collect_ports(&edges, &nodes, &config, &selection, WIDTH, FONT);
        assert_eq!(
            ports[&b].iter().map(|p| p.line).collect::<Vec<_>>(),
            vec![1],
            "line 2 is cut off: its port sits on the marker row"
        );
    }

    #[test]
    fn ports_of_selected_edges_are_emphasized() {
        let (nodes, a, b) = two_files();
        let mut edges = EdgeStore::default();
        edges.add_spanned(a, b, None, line(1), line(1), None);
        let mut selection = Selection::default();
        selection.select(a);
        let ports = collect(&edges, &nodes, &selection);
        assert!(ports.values().flatten().all(|p| p.emphasized));
    }
}
