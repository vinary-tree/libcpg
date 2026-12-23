//! Source-order metamorphic law for import/export overlays.
//!
//! Merging files intentionally renumbers program-local nodes and file indices.
//! Compare the full import evidence after translating those identities back
//! to immutable source paths and per-file node identifiers.

use std::collections::{BTreeMap, BTreeSet};

use libcpg::{
    build_import_graph, merge_programs, CodePropertyGraph, CpgEdge, CpgEdgeKind, CpgNode,
    CpgNodeKind, EdgeId, Language, MethodSignature, NodeId, SourceRange, Visibility,
};
use proptest::prelude::*;

type SourceNode = (String, NodeId);
type OverlayEdge = (SourceNode, SourceNode, String, Option<String>);
type Resolution = (String, String, Vec<String>, Vec<String>, Vec<SourceNode>);

#[derive(Debug, PartialEq, Eq)]
struct Observation {
    exports: BTreeMap<String, Vec<SourceNode>>,
    dependencies: BTreeSet<(String, String, SourceNode)>,
    resolutions: BTreeMap<SourceNode, Resolution>,
    overlay_edges: Vec<OverlayEdge>,
    emitted_edges: usize,
    total_edges: usize,
}

fn node(kind: CpgNodeKind) -> CpgNode {
    CpgNode::new(NodeId::new(0), kind, SourceRange::default())
}

fn function(name: &str) -> CpgNodeKind {
    CpgNodeKind::Function {
        signature: Box::new(MethodSignature {
            name: name.into(),
            params: Default::default(),
            return_type: None,
            is_static: false,
            is_async: false,
            visibility: Visibility::Public,
        }),
    }
}

fn child(cpg: &mut CodePropertyGraph, parent: NodeId, kind: CpgNodeKind) -> NodeId {
    let child = cpg.add_node(node(kind));
    cpg.connect(parent, child, CpgEdgeKind::AstChild);
    child
}

fn files(preexisting_labeled_export: bool) -> Vec<CodePropertyGraph> {
    let mut app = CodePropertyGraph::new(Language::Rust).with_source_path("src/app.rs");
    let app_root = app.add_node(node(CpgNodeKind::Root));
    for path in [
        "use crate::math::add;",
        "use crate::math::add;",
        "use crate::tool::add;",
        "use crate::ghost::add;",
    ] {
        child(
            &mut app,
            app_root,
            CpgNodeKind::Import { path: path.into() },
        );
    }

    let library = |path: &str| {
        let mut graph = CodePropertyGraph::new(Language::Rust).with_source_path(path);
        let root = graph.add_node(node(CpgNodeKind::Root));
        let declaration = child(&mut graph, root, function("add"));
        if preexisting_labeled_export && path == "src/math.rs" {
            graph
                .add_edge(
                    CpgEdge::new(EdgeId::new(0), root, declaration, CpgEdgeKind::Exports)
                        .with_label("legacy"),
                )
                .expect("represented export endpoints");
        }
        graph
    };
    vec![
        app,
        library("src/math.rs"),
        library("src/left/tool.rs"),
        library("src/right/tool.rs"),
    ]
}

fn observe(files: Vec<CodePropertyGraph>) -> Observation {
    let mut program = merge_programs(files);
    let first = build_import_graph(&mut program);
    let emitted_edges = first.emitted_edges;
    let total_edges = program.cpg.edge_count();
    let nodes: BTreeMap<NodeId, SourceNode> = program
        .files
        .iter()
        .flat_map(|scope| {
            let path = scope
                .source_path
                .as_deref()
                .expect("source path")
                .to_owned();
            scope
                .node_map
                .iter()
                .map(move |(&local, &global)| (global, (path.clone(), local)))
        })
        .collect();
    let paths: Vec<String> = program
        .files
        .iter()
        .map(|scope| {
            scope
                .source_path
                .as_deref()
                .expect("source path")
                .to_owned()
        })
        .collect();
    let stable = |node: NodeId| nodes.get(&node).expect("translated node").clone();

    let exports = first
        .exports
        .iter()
        .map(|(&file, declarations)| {
            (
                paths[file].clone(),
                declarations.iter().copied().map(&stable).collect(),
            )
        })
        .collect();
    let dependencies = first
        .dependencies
        .iter()
        .map(|dependency| {
            (
                paths[dependency.importer].clone(),
                paths[dependency.exporter].clone(),
                stable(dependency.import),
            )
        })
        .collect();
    let resolutions = first
        .resolutions
        .values()
        .map(|resolution| {
            let mut targets: Vec<_> = resolution
                .target_files
                .iter()
                .map(|&file| paths[file].clone())
                .collect();
            targets.sort();
            let mut imported: Vec<_> = resolution
                .imported_nodes
                .iter()
                .copied()
                .map(&stable)
                .collect();
            imported.sort();
            (
                stable(resolution.import),
                (
                    resolution.path.to_string(),
                    format!("{:?}", resolution.kind),
                    resolution.matched_alias.clone(),
                    targets,
                    imported,
                ),
            )
        })
        .collect();
    let mut overlay_edges: Vec<_> = program
        .cpg
        .edges()
        .filter(|edge| matches!(edge.kind, CpgEdgeKind::Imports | CpgEdgeKind::Exports))
        .map(|edge| {
            (
                stable(edge.source),
                stable(edge.target),
                format!("{:?}", edge.kind),
                edge.label.as_deref().map(str::to_owned),
            )
        })
        .collect();
    overlay_edges.sort();

    let repeated = build_import_graph(&mut program);
    assert_eq!(repeated.emitted_edges, 0, "overlay must be idempotent");
    assert_eq!(program.cpg.edge_count(), total_edges);
    Observation {
        exports,
        dependencies,
        resolutions,
        overlay_edges,
        emitted_edges,
        total_edges,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn generated_source_order_preserves_normalized_import_evidence(
        keys in prop::array::uniform4(any::<u8>()),
        preexisting_labeled_export in any::<bool>(),
    ) {
        let baseline = observe(files(preexisting_labeled_export));
        let kinds: Vec<_> = baseline
            .resolutions
            .values()
            .map(|resolution| resolution.1.as_str())
            .collect();
        prop_assert_eq!(
            kinds.iter().filter(|&&kind| kind == "Exact").count(),
            2,
            "both repeated exact imports must be represented"
        );
        prop_assert_eq!(
            kinds.iter().filter(|&&kind| kind == "Ambiguous").count(),
            1,
            "a tied strongest alias must remain ambiguous"
        );
        prop_assert_eq!(
            kinds.iter().filter(|&&kind| kind == "External").count(),
            1,
            "an absent alias must remain external"
        );
        prop_assert_eq!(baseline.dependencies.len(), 2);
        let mut reordered: Vec<_> = files(preexisting_labeled_export)
            .into_iter()
            .enumerate()
            .collect();
        reordered.sort_by_key(|(index, _)| (keys[*index], *index));
        let actual = observe(reordered.into_iter().map(|(_, graph)| graph).collect());
        prop_assert_eq!(actual, baseline);
    }
}

#[test]
fn all_four_file_orders_preserve_normalized_import_evidence() {
    for preexisting_labeled_export in [false, true] {
        let baseline = observe(files(preexisting_labeled_export));
        for first in 0..4 {
            for second in 0..4 {
                for third in 0..4 {
                    for fourth in 0..4 {
                        let order = [first, second, third, fourth];
                        if order.iter().copied().collect::<BTreeSet<_>>().len() != 4 {
                            continue;
                        }
                        let source = files(preexisting_labeled_export);
                        let reordered = order.map(|index| source[index].clone()).to_vec();
                        assert_eq!(
                            observe(reordered),
                            baseline,
                            "source order {order:?}, labeled export {preexisting_labeled_export}"
                        );
                    }
                }
            }
        }
    }
}
