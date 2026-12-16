# The CST tint paints declarations, not every named node, and stops at L5

Zoomed out, a Classic node was tinted once for every named node of its
syntax tree, so identifiers, literals and types stacked up to six layers
over the declaration that holds them and the node came out far more vivid
than the reference. The tint now paints what the Symbol Mapping lists while
Semantic Nodes Only is on, and nothing at the farthest level (TASK-138.5,
decision-192).

## Which nodes are listed

[collect_tint](spatialcoding://construct?path=src%2Fui%2Fcst_panel.rs%3A%3Acollect_tint&excerpt=semantic%3A)
marks each item with the rule the mapping uses for its rows, so the tint is
built once and the switch is read when painting.

- `src/ui/cst_panel.rs::TintItem`
- `src/ui/cst_panel.rs::collect_tint()`

## Painting

[paint_cst_tint](spatialcoding://construct?path=src%2Fapp.rs%3A%3Apaint_cst_tint&excerpt=settings.semantic_only)
skips an item that is not listed while the switch is on.
[cst_base_alpha](spatialcoding://construct?path=src%2Fnodes%2Flod.rs%3A%3ALodLevel%3A%3Acst_base_alpha)
is 0 at L5, where a node is a plain block.

- `src/app.rs::paint_cst_tint()`
- `src/nodes/lod.rs::impl LodLevel::cst_base_alpha()`

## Tests

- `src/ui/cst_panel.rs::tests::a_tint_item_says_whether_the_symbol_mapping_lists_its_node()`
- `tests/e2e/cst_panel.rs::the_tint_paints_what_the_symbol_mapping_lists()`
- `tests/e2e/cst_panel.rs::turning_semantic_nodes_only_off_tints_every_named_node()`
- `tests/e2e/cst_panel.rs::no_cst_tint_is_drawn_at_l5()`
