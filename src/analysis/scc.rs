//! Strongly-connected-component analysis for deterministic graph projections.
//!
//! The implementation uses an iterative Tarjan decomposition over dense
//! internal vertex indices. Graph traversal and AST scope discovery use
//! explicit work stacks, so deeply
//! nested source or long graph paths cannot overflow the native stack.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{CfgEdgeKind, CodePropertyGraph, CpgEdgeKind, CpgNodeKind, NodeId};

use super::ifds::{CallOverrides, CalleeRef};
use super::projection::{GraphProjection, ProjectionKind};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

/// The directed graph projection decomposed into SCCs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub enum SccProjection {
    /// One function's intraprocedural control-flow graph.
    ControlFlow {
        /// Function whose CFG was analyzed.
        function: NodeId,
    },
    /// The function-to-function call graph for the whole CPG.
    CallGraph,
    /// A direct [`GraphProjection`] analysis for another projection kind.
    Projection(ProjectionKind),
}

/// One maximal strongly-connected component.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SccComponent {
    /// Stable index into [`SccDecomposition::components`].
    pub id: usize,
    /// Component members, sorted by [`NodeId::as_u32`].
    pub nodes: Vec<NodeId>,
    /// Whether the component contains a directed cycle.
    ///
    /// Every component with multiple nodes is cyclic. A singleton is cyclic
    /// only when the projected graph contains a self-loop.
    pub cyclic: bool,
}

impl SccComponent {
    /// Returns true for a one-node component with a self-loop.
    pub fn is_self_cycle(&self) -> bool {
        self.cyclic && self.nodes.len() == 1
    }

    /// Returns true for a cycle containing multiple nodes.
    pub fn is_multi_node_cycle(&self) -> bool {
        self.nodes.len() > 1
    }
}

/// One edge in the SCC condensation graph.
///
/// Condensation edges connect distinct component ids. The condensation graph
/// is always a directed acyclic graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SccCondensationEdge {
    /// Source component id.
    pub source: usize,
    /// Target component id.
    pub target: usize,
}

/// Complete SCC partition and its acyclic condensation graph.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct SccDecomposition {
    /// Projection that was analyzed.
    pub projection: SccProjection,
    /// Maximal SCCs, deterministically ordered by their smallest node id.
    pub components: Vec<SccComponent>,
    /// Node-to-component lookup. Every analyzed node appears exactly once.
    pub component_by_node: BTreeMap<NodeId, usize>,
    /// Deduplicated condensation-DAG edges, sorted by `(source, target)`.
    pub condensation_edges: Vec<SccCondensationEdge>,
}

impl SccDecomposition {
    /// Returns the component containing `node`.
    pub fn component_of(&self, node: NodeId) -> Option<&SccComponent> {
        let id = *self.component_by_node.get(&node)?;
        self.components.get(id)
    }

    /// Iterates only the components that contain a directed cycle.
    pub fn cyclic_components(&self) -> impl Iterator<Item = &SccComponent> {
        self.components.iter().filter(|component| component.cyclic)
    }

    /// Returns true when the projected graph contains no directed cycle.
    pub fn is_acyclic(&self) -> bool {
        self.components.iter().all(|component| !component.cyclic)
    }

    /// Number of projected graph nodes in the partition.
    pub fn node_count(&self) -> usize {
        self.component_by_node.len()
    }
}

/// Errors reported by function-scoped SCC analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SccAnalysisError {
    /// The requested node does not exist in the CPG.
    #[error("SCC analysis node does not exist: {0:?}")]
    UnknownNode(NodeId),
    /// The requested node exists but is not a function.
    #[error("control-flow SCC analysis requires a function node: {0:?}")]
    NotAFunction(NodeId),
}

/// Decomposes one function's intraprocedural CFG into SCCs.
///
/// Nested functions are separate scopes and are not folded into the enclosing
/// function. Interprocedural `CfgEdgeKind::Call` edges whose target is outside
/// the function are likewise excluded. The function entry is retained as an
/// isolated singleton when it has no CFG edges.
pub fn control_flow_sccs(
    cpg: &CodePropertyGraph,
    function: NodeId,
) -> Result<SccDecomposition, SccAnalysisError> {
    let Some(function_node) = cpg.node(function) else {
        return Err(SccAnalysisError::UnknownNode(function));
    };
    if !matches!(function_node.kind, CpgNodeKind::Function { .. }) {
        return Err(SccAnalysisError::NotAFunction(function));
    }

    let scope = function_scope_nodes(cpg, function);
    let mut node_set = FxHashSet::default();
    node_set.insert(function);

    for edge in cpg.cfg_overlay_edges() {
        if scope.contains(&edge.source) && scope.contains(&edge.target) {
            node_set.insert(edge.source);
            node_set.insert(edge.target);
        }
    }

    let nodes = sorted_nodes(node_set);
    let adjacency = adjacency_from_edges(
        &nodes,
        cpg.cfg_overlay_edges()
            .map(|edge| (edge.source, edge.target)),
    );
    Ok(decompose(
        SccProjection::ControlFlow { function },
        nodes,
        adjacency,
    ))
}

/// Decomposes the whole CPG's resolved function call graph into SCCs.
///
/// Call-site-to-callee edges (`CallSite`, `StaticCall`, and `DynamicCall`) are
/// collapsed to caller-function-to-callee-function edges. Resolved
/// `CpgNodeKind::Call::target` values and CFG `Call` edges are accepted too,
/// because the built-in CFG extractor represents resolved calls that way.
/// Unresolved calls and edges to non-function targets do not invent vertices.
pub fn call_graph_sccs(cpg: &CodePropertyGraph) -> SccDecomposition {
    let nodes = sorted_nodes(cpg.functions().map(|node| node.id));
    let adjacency = adjacency_from_edges(&nodes, call_graph_edges(cpg, &nodes));
    decompose(SccProjection::CallGraph, nodes, adjacency)
}

/// Decomposes the call graph after replacing the callee of selected call
/// sites.
///
/// `overrides` maps a call-site node to the callee a more precise source
/// than the graph, such as a compiler, determined for it. For a call site
/// with an entry, the graph's own call evidence at that node is ignored:
/// [`CalleeRef::Resolved`] of a represented function contributes exactly
/// that edge, and every other entry contributes none. A call site without an
/// entry is read as [`call_graph_sccs`] reads it, so an empty map gives the
/// same decomposition.
///
/// Pass the result, with the same map, to
/// [`solve_summaries_with_overrides`](crate::solve_summaries_with_overrides):
/// the solver evaluates callees first, so the components and the resolver
/// must agree on every call.
pub fn call_graph_sccs_with_overrides(
    cpg: &CodePropertyGraph,
    overrides: &CallOverrides,
) -> SccDecomposition {
    let nodes = sorted_nodes(cpg.functions().map(|node| node.id));
    let edges = call_graph_edges_with_overrides(cpg, &nodes, overrides);
    let adjacency = adjacency_from_edges(&nodes, edges);
    decompose(SccProjection::CallGraph, nodes, adjacency)
}

/// Decomposes any deterministic [`GraphProjection`] into SCCs.
///
/// The projection's canonical dense node order and sorted CSR successors feed
/// the same iterative Tarjan engine used by [`control_flow_sccs`] and
/// [`call_graph_sccs`]. Known CFG and call-graph kinds retain their specialized
/// [`SccProjection`] provenance; every other kind records the originating
/// [`ProjectionKind`] directly.
pub fn projection_sccs(projection: &GraphProjection) -> SccDecomposition {
    let provenance = match projection.kind {
        ProjectionKind::ControlFlow { function } => SccProjection::ControlFlow { function },
        ProjectionKind::CallGraph => SccProjection::CallGraph,
        kind => SccProjection::Projection(kind),
    };
    let adjacency = (0..projection.node_count())
        .map(|dense| projection.successors(dense as DenseNodeId).to_vec())
        .collect();
    decompose(provenance, projection.nodes.clone(), adjacency)
}

/// Derives resolved caller-function to callee-function edges for `nodes`.
///
/// Both SCC analysis and the public call-graph projection consume this helper
/// so their interpretation of CPG call encodings cannot drift apart.
pub(crate) fn call_graph_edges(cpg: &CodePropertyGraph, nodes: &[NodeId]) -> Vec<(NodeId, NodeId)> {
    call_graph_edges_with_overrides(cpg, nodes, &CallOverrides::new())
}

/// [`call_graph_edges`] with the callee of each overridden call site taken
/// from `overrides` instead of from the graph.
pub(crate) fn call_graph_edges_with_overrides(
    cpg: &CodePropertyGraph,
    nodes: &[NodeId],
    overrides: &CallOverrides,
) -> Vec<(NodeId, NodeId)> {
    let node_indices = dense_node_indices(nodes);
    let mut edges = FxHashSet::default();

    for &caller in nodes {
        for source in function_scope_nodes(cpg, caller) {
            match overrides.get(&source) {
                Some(CalleeRef::Resolved(target)) => {
                    if node_indices.contains_key(target) {
                        edges.insert((caller, *target));
                    }
                    continue;
                }
                Some(CalleeRef::External(_) | CalleeRef::Unresolved(_)) => continue,
                None => {}
            }
            if let Some(node) = cpg.node(source) {
                if let CpgNodeKind::Call {
                    target: Some(target),
                    ..
                } = &node.kind
                {
                    if node_indices.contains_key(target) {
                        edges.insert((caller, *target));
                    }
                }
            }

            for edge in cpg.outgoing_edges(source) {
                let is_resolved_call = edge.kind.is_call()
                    || matches!(edge.kind, CpgEdgeKind::ControlFlow(CfgEdgeKind::Call));
                if is_resolved_call && node_indices.contains_key(&edge.target) {
                    edges.insert((caller, edge.target));
                }
            }
        }
    }

    heap_sorted(edges)
}

/// Returns a function and its AST descendants, stopping before nested
/// functions. The traversal follows edges rather than parent pointers so it is
/// correct for both parser-built and hand-built CPGs.
pub(crate) fn function_scope_nodes(cpg: &CodePropertyGraph, function: NodeId) -> FxHashSet<NodeId> {
    let mut scope = FxHashSet::default();
    let mut stack = vec![function];

    while let Some(node) = stack.pop() {
        if !scope.insert(node) {
            continue;
        }
        let mut children = cpg.ast_children(node).to_vec();
        children.reverse();
        for child in children {
            if child != function
                && cpg
                    .node(child)
                    .is_some_and(|node| matches!(node.kind, CpgNodeKind::Function { .. }))
            {
                continue;
            }
            stack.push(child);
        }
    }

    scope
}

pub(crate) fn sorted_nodes(nodes: impl IntoIterator<Item = NodeId>) -> Vec<NodeId> {
    let mut nodes = heap_sorted(nodes);
    nodes.dedup();
    nodes
}

/// Returns values in ascending order with all traversal state on the heap.
///
/// Rust's slice sorting implementation may use native-stack recursion. Graph
/// projections deliberately support deep inputs on small stacks, so the SCC
/// substrate uses a binary heap for every input-sized canonicalization step.
pub(crate) fn heap_sorted<T: Ord>(values: impl IntoIterator<Item = T>) -> Vec<T> {
    let iterator = values.into_iter();
    let mut heap = BinaryHeap::with_capacity(iterator.size_hint().0);
    for value in iterator {
        heap.push(Reverse(value));
    }
    let mut ordered = Vec::with_capacity(heap.len());
    while let Some(Reverse(value)) = heap.pop() {
        ordered.push(value);
    }
    ordered
}

pub(crate) type DenseNodeId = u32;

fn dense_node_indices(nodes: &[NodeId]) -> FxHashMap<NodeId, DenseNodeId> {
    let mut indices = FxHashMap::default();
    indices.reserve(nodes.len());
    for (index, &node) in nodes.iter().enumerate() {
        let index = DenseNodeId::try_from(index)
            .expect("projected node count cannot exceed the NodeId domain");
        indices.insert(node, index);
    }
    indices
}

pub(crate) fn adjacency_from_edges(
    nodes: &[NodeId],
    edges: impl IntoIterator<Item = (NodeId, NodeId)>,
) -> Vec<Vec<DenseNodeId>> {
    let node_indices = dense_node_indices(nodes);
    let mut adjacency = vec![Vec::new(); nodes.len()];
    for (source, target) in edges {
        if let (Some(&source_index), Some(&target_index)) =
            (node_indices.get(&source), node_indices.get(&target))
        {
            adjacency[source_index as usize].push(target_index);
        }
    }
    normalize_adjacency(&mut adjacency);
    adjacency
}

pub(crate) fn normalize_adjacency(adjacency: &mut [Vec<DenseNodeId>]) {
    for successors in adjacency {
        let mut ordered = heap_sorted(std::mem::take(successors));
        ordered.dedup();
        *successors = ordered;
    }
}

#[derive(Debug, Clone, Copy)]
struct DfsFrame {
    node: usize,
    next_successor: usize,
}

/// Iterative Tarjan decomposition over normalized dense adjacency lists.
pub(crate) fn decompose(
    projection: SccProjection,
    nodes: Vec<NodeId>,
    adjacency: Vec<Vec<DenseNodeId>>,
) -> SccDecomposition {
    const UNVISITED: usize = usize::MAX;
    const ASSIGNED: usize = usize::MAX - 1;

    debug_assert_eq!(nodes.len(), adjacency.len());
    let node_count = nodes.len();
    let mut discovery = vec![UNVISITED; node_count];
    let mut low_link = vec![0; node_count];
    let mut next_index = 0usize;
    let mut active_nodes = Vec::with_capacity(node_count);
    let mut dfs_stack = Vec::with_capacity(node_count);
    let mut component_nodes = Vec::new();

    for start in 0..node_count {
        if discovery[start] != UNVISITED {
            continue;
        }

        debug_assert!(next_index < ASSIGNED);
        discovery[start] = next_index;
        low_link[start] = next_index;
        next_index += 1;
        active_nodes.push(start);
        dfs_stack.push(DfsFrame {
            node: start,
            next_successor: 0,
        });

        while let Some(frame) = dfs_stack.last().copied() {
            let node = frame.node;
            if frame.next_successor < adjacency[node].len() {
                let successor = adjacency[node][frame.next_successor] as usize;
                dfs_stack
                    .last_mut()
                    .expect("the current Tarjan DFS frame must exist")
                    .next_successor += 1;

                match discovery[successor] {
                    UNVISITED => {
                        debug_assert!(next_index < ASSIGNED);
                        discovery[successor] = next_index;
                        low_link[successor] = next_index;
                        next_index += 1;
                        active_nodes.push(successor);
                        dfs_stack.push(DfsFrame {
                            node: successor,
                            next_successor: 0,
                        });
                    }
                    ASSIGNED => {}
                    successor_index => {
                        low_link[node] = low_link[node].min(successor_index);
                    }
                }
                continue;
            }

            dfs_stack.pop();
            if low_link[node] == discovery[node] {
                let mut component = Vec::new();
                loop {
                    let member = active_nodes
                        .pop()
                        .expect("a Tarjan component root must remain on the active stack");
                    discovery[member] = ASSIGNED;
                    component.push(member);
                    if member == node {
                        break;
                    }
                }
                component_nodes.push(heap_sorted(component));
            }

            if let Some(parent) = dfs_stack.last() {
                low_link[parent.node] = low_link[parent.node].min(low_link[node]);
            }
        }
    }

    debug_assert!(active_nodes.is_empty());
    let component_nodes = heap_sorted(
        component_nodes
            .into_iter()
            .map(|component| (component[0], component)),
    )
    .into_iter()
    .map(|(_, component)| component)
    .collect::<Vec<_>>();

    let mut components = Vec::with_capacity(component_nodes.len());
    let mut component_by_node = BTreeMap::new();
    let mut component_by_index = vec![usize::MAX; node_count];
    for (id, component_indices) in component_nodes.into_iter().enumerate() {
        let cyclic = component_indices.len() > 1
            || component_indices.first().is_some_and(|&node| {
                adjacency[node]
                    .binary_search(&(node as DenseNodeId))
                    .is_ok()
            });
        let mut component_node_ids = Vec::with_capacity(component_indices.len());
        for node_index in component_indices {
            let node = nodes[node_index];
            component_by_index[node_index] = id;
            component_by_node.insert(node, id);
            component_node_ids.push(node);
        }
        components.push(SccComponent {
            id,
            nodes: component_node_ids,
            cyclic,
        });
    }

    let mut condensation_set = FxHashSet::default();
    for (source, targets) in adjacency.iter().enumerate() {
        let source_component = component_by_index[source];
        for &target in targets {
            let target_component = component_by_index[target as usize];
            if source_component != target_component {
                condensation_set.insert((source_component, target_component));
            }
        }
    }
    let condensation_edges = heap_sorted(condensation_set)
        .into_iter()
        .map(|(source, target)| SccCondensationEdge { source, target })
        .collect();

    SccDecomposition {
        projection,
        components,
        component_by_node,
        condensation_edges,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CfgEdgeKind, CpgNode, Language, MethodSignature, ScopeId, SourceRange, Visibility,
    };
    use proptest::prelude::*;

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
                visibility: Visibility::Private,
            }),
        }
    }

    fn ast(cpg: &mut CodePropertyGraph, parent: NodeId, child: NodeId) {
        cpg.connect(parent, child, CpgEdgeKind::AstChild);
    }

    fn cfg(cpg: &mut CodePropertyGraph, source: NodeId, target: NodeId) {
        cpg.connect(
            source,
            target,
            CpgEdgeKind::ControlFlow(CfgEdgeKind::Sequential),
        );
    }

    #[test]
    fn heap_sorted_emits_each_input_value_exactly_once() {
        let values = vec![3, 1, 2, 1, 5, 4];

        let ordered = heap_sorted(values.clone());

        assert_eq!(ordered, vec![1, 1, 2, 3, 4, 5]);
        assert_eq!(ordered.len(), values.len());
    }

    proptest! {
        #[test]
        fn heap_sorted_preserves_the_input_multiset(
            values in prop::collection::vec(any::<i32>(), 0..2_048),
        ) {
            let mut counts = BTreeMap::<i32, usize>::new();
            for &value in &values {
                *counts.entry(value).or_default() += 1;
            }
            let expected = counts
                .into_iter()
                .flat_map(|(value, count)| std::iter::repeat_n(value, count))
                .collect::<Vec<_>>();

            let ordered = heap_sorted(values);

            prop_assert_eq!(ordered, expected);
        }
    }

    #[test]
    fn cfg_partition_finds_loop_self_cycle_and_condensation_edges() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let function = cpg.add_node(node(function("f")));
        let block = cpg.add_node(node(CpgNodeKind::Block {
            scope: ScopeId::GLOBAL,
        }));
        let head = cpg.add_node(node(CpgNodeKind::While));
        let body = cpg.add_node(node(CpgNodeKind::Assignment {
            operator: "=".into(),
        }));
        let tail = cpg.add_node(node(CpgNodeKind::Return));
        for child in [block, head, body, tail] {
            ast(&mut cpg, function, child);
        }
        cfg(&mut cpg, function, block);
        cfg(&mut cpg, block, head);
        cfg(&mut cpg, head, body);
        cfg(&mut cpg, body, head);
        cfg(&mut cpg, head, tail);
        cfg(&mut cpg, tail, tail);

        let result = control_flow_sccs(&cpg, function).expect("valid function");
        assert_eq!(result.node_count(), 5);
        assert_eq!(result.components.len(), 4);
        assert_eq!(
            result.component_of(head).expect("loop component").nodes,
            vec![head, body]
        );
        assert!(result.component_of(head).expect("loop component").cyclic);
        assert!(result
            .component_of(tail)
            .expect("tail component")
            .is_self_cycle());
        assert_eq!(result.cyclic_components().count(), 2);
        assert!(!result.is_acyclic());
        assert!(result
            .condensation_edges
            .iter()
            .all(|edge| edge.source != edge.target));
    }

    #[test]
    fn cfg_scope_excludes_nested_functions_and_interprocedural_call_edges() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let outer = cpg.add_node(node(function("outer")));
        let outer_body = cpg.add_node(node(CpgNodeKind::Block {
            scope: ScopeId::GLOBAL,
        }));
        let call = cpg.add_node(node(CpgNodeKind::Call {
            target: None,
            is_method: false,
        }));
        let nested = cpg.add_node(node(function("nested")));
        let nested_body = cpg.add_node(node(CpgNodeKind::Block {
            scope: ScopeId::GLOBAL,
        }));
        ast(&mut cpg, outer, outer_body);
        ast(&mut cpg, outer_body, call);
        ast(&mut cpg, outer_body, nested);
        ast(&mut cpg, nested, nested_body);
        cfg(&mut cpg, outer, outer_body);
        cfg(&mut cpg, outer_body, call);
        cpg.connect(call, nested, CpgEdgeKind::ControlFlow(CfgEdgeKind::Call));
        cfg(&mut cpg, nested, nested_body);
        cfg(&mut cpg, nested_body, nested);

        let outer_result = control_flow_sccs(&cpg, outer).expect("outer CFG");
        assert_eq!(outer_result.node_count(), 3);
        assert!(outer_result.component_of(nested).is_none());
        assert!(outer_result.is_acyclic());

        let nested_result = control_flow_sccs(&cpg, nested).expect("nested CFG");
        assert_eq!(nested_result.node_count(), 2);
        assert_eq!(nested_result.cyclic_components().count(), 1);
    }

    #[test]
    fn empty_cfg_retains_the_function_as_an_isolated_component() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let function = cpg.add_node(node(function("empty")));

        let result = control_flow_sccs(&cpg, function).expect("empty function CFG");
        assert_eq!(result.node_count(), 1);
        assert_eq!(result.components[0].nodes, vec![function]);
        assert!(result.is_acyclic());
    }

    #[test]
    fn cfg_rejects_unknown_and_non_function_nodes() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let block = cpg.add_node(node(CpgNodeKind::Block {
            scope: ScopeId::GLOBAL,
        }));
        assert_eq!(
            control_flow_sccs(&cpg, NodeId::new(999)),
            Err(SccAnalysisError::UnknownNode(NodeId::new(999)))
        );
        assert_eq!(
            control_flow_sccs(&cpg, block),
            Err(SccAnalysisError::NotAFunction(block))
        );
    }

    #[test]
    fn call_graph_finds_mutual_and_direct_recursion_from_both_edge_encodings() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let a = cpg.add_node(node(function("a")));
        let b = cpg.add_node(node(function("b")));
        let c = cpg.add_node(node(function("c")));
        let isolated = cpg.add_node(node(function("isolated")));
        let call_ab = cpg.add_node(node(CpgNodeKind::Call {
            target: Some(b),
            is_method: false,
        }));
        let call_ba = cpg.add_node(node(CpgNodeKind::Call {
            target: None,
            is_method: false,
        }));
        let call_cc = cpg.add_node(node(CpgNodeKind::Call {
            target: Some(c),
            is_method: false,
        }));
        ast(&mut cpg, a, call_ab);
        ast(&mut cpg, b, call_ba);
        ast(&mut cpg, c, call_cc);
        cpg.connect(call_ba, a, CpgEdgeKind::StaticCall);

        let result = call_graph_sccs(&cpg);
        assert_eq!(result.node_count(), 4);
        assert_eq!(result.components.len(), 3);
        assert_eq!(
            result.component_of(a).expect("mutual component").nodes,
            vec![a, b]
        );
        assert!(result
            .component_of(a)
            .expect("mutual component")
            .is_multi_node_cycle());
        assert!(result
            .component_of(c)
            .expect("direct component")
            .is_self_cycle());
        assert!(
            !result
                .component_of(isolated)
                .expect("isolated component")
                .cyclic
        );
    }

    #[test]
    fn call_graph_does_not_attribute_nested_calls_to_the_outer_function() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let outer = cpg.add_node(node(function("outer")));
        let nested = cpg.add_node(node(function("nested")));
        let target = cpg.add_node(node(function("target")));
        let call = cpg.add_node(node(CpgNodeKind::Call {
            target: Some(target),
            is_method: false,
        }));
        ast(&mut cpg, outer, nested);
        ast(&mut cpg, nested, call);
        cpg.connect(target, nested, CpgEdgeKind::CallSite);

        let result = call_graph_sccs(&cpg);
        assert!(!result.component_of(outer).expect("outer").cyclic);
        assert_eq!(
            result.component_of(nested).expect("nested/target").nodes,
            vec![nested, target]
        );
    }

    #[test]
    fn iterative_decomposition_handles_a_deep_graph_without_native_recursion() {
        const NODE_COUNT: u32 = 50_000;
        let nodes: Vec<NodeId> = (0..NODE_COUNT).map(NodeId::new).collect();
        let adjacency: Vec<Vec<DenseNodeId>> = (0..NODE_COUNT)
            .map(|node| {
                if node + 1 < NODE_COUNT {
                    vec![node + 1]
                } else {
                    Vec::new()
                }
            })
            .collect();

        let result = decompose(SccProjection::CallGraph, nodes, adjacency);
        assert_eq!(result.node_count(), NODE_COUNT as usize);
        assert_eq!(result.components.len(), NODE_COUNT as usize);
        assert!(result.is_acyclic());
        assert_eq!(result.condensation_edges.len(), NODE_COUNT as usize - 1);
    }

    #[test]
    fn iterative_decomposition_handles_a_deep_cycle_without_native_recursion() {
        const NODE_COUNT: u32 = 50_000;
        let nodes: Vec<NodeId> = (0..NODE_COUNT).map(NodeId::new).collect();
        let adjacency: Vec<Vec<DenseNodeId>> = (0..NODE_COUNT)
            .map(|node| vec![(node + 1) % NODE_COUNT])
            .collect();

        let result = decompose(SccProjection::CallGraph, nodes, adjacency);
        assert_eq!(result.node_count(), NODE_COUNT as usize);
        assert_eq!(result.components.len(), 1);
        assert_eq!(result.components[0].nodes.len(), NODE_COUNT as usize);
        assert!(result.components[0].cyclic);
        assert!(result.condensation_edges.is_empty());
    }

    #[test]
    fn iterative_tarjan_is_deterministic_for_sparse_node_ids() {
        let nodes = vec![
            NodeId::new(7),
            NodeId::new(1_000_000),
            NodeId::new(u32::MAX),
        ];
        let edges = [
            (nodes[0], nodes[2]),
            (nodes[2], nodes[0]),
            (nodes[1], nodes[2]),
            (nodes[1], nodes[1]),
        ];
        let forward = decompose(
            SccProjection::CallGraph,
            nodes.clone(),
            adjacency_from_edges(&nodes, edges.iter().copied()),
        );
        let reversed_with_duplicates = decompose(
            SccProjection::CallGraph,
            nodes.clone(),
            adjacency_from_edges(
                &nodes,
                edges.iter().rev().copied().chain(edges.iter().copied()),
            ),
        );

        assert_eq!(reversed_with_duplicates, forward);
        assert_eq!(forward.components[0].nodes, vec![nodes[0], nodes[2]]);
        assert_eq!(forward.components[1].nodes, vec![nodes[1]]);
        assert!(forward.components[0].is_multi_node_cycle());
        assert!(forward.components[1].is_self_cycle());
        assert_eq!(
            forward.condensation_edges,
            vec![SccCondensationEdge {
                source: 1,
                target: 0,
            }]
        );
    }

    #[test]
    fn direct_projection_sccs_preserve_kind_and_stable_membership() {
        let projection = GraphProjection::from_edges(
            ProjectionKind::ModuleGraph,
            [
                NodeId::new(40),
                NodeId::new(10),
                NodeId::new(30),
                NodeId::new(20),
            ],
            [
                (NodeId::new(10), NodeId::new(20), 1.0),
                (NodeId::new(20), NodeId::new(10), 1.0),
                (NodeId::new(20), NodeId::new(30), 1.0),
            ],
        );

        let result = projection_sccs(&projection);
        assert_eq!(
            result.projection,
            SccProjection::Projection(ProjectionKind::ModuleGraph)
        );
        assert_eq!(result.node_count(), 4);
        assert_eq!(
            result.components[0].nodes,
            vec![NodeId::new(10), NodeId::new(20)]
        );
        assert!(result.components[0].is_multi_node_cycle());
        assert_eq!(result.components[1].nodes, vec![NodeId::new(30)]);
        assert_eq!(result.components[2].nodes, vec![NodeId::new(40)]);
        assert_eq!(
            result.condensation_edges,
            vec![SccCondensationEdge {
                source: 0,
                target: 1,
            }]
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// Differential oracle: for arbitrary small directed graphs, the
        /// iterative implementation returns exactly petgraph's Tarjan
        /// partition, including singleton self-loop components.
        #[test]
        fn iterative_tarjan_matches_petgraph_tarjan(
            node_count in 1usize..24,
            raw_edges in prop::collection::vec((0usize..24, 0usize..24), 0..96),
        ) {
            let nodes: Vec<NodeId> = (0..node_count as u32).map(NodeId::new).collect();
            let edges: Vec<(usize, usize)> = raw_edges
                .into_iter()
                .filter(|(source, target)| *source < node_count && *target < node_count)
                .collect();
            let adjacency = adjacency_from_edges(
                &nodes,
                edges
                    .iter()
                    .map(|&(source, target)| (nodes[source], nodes[target])),
            );

            let actual = decompose(SccProjection::CallGraph, nodes.clone(), adjacency);
            let mut graph = petgraph::graph::DiGraph::<(), ()>::new();
            let graph_nodes: Vec<_> = (0..node_count).map(|_| graph.add_node(())).collect();
            for &(source, target) in &edges {
                graph.add_edge(graph_nodes[source], graph_nodes[target], ());
            }

            let mut expected: Vec<Vec<u32>> = petgraph::algo::tarjan_scc(&graph)
                .into_iter()
                .map(|mut component| {
                    let mut ids: Vec<u32> = component
                        .drain(..)
                        .map(|node| node.index() as u32)
                        .collect();
                    ids.sort_unstable();
                    ids
                })
                .collect();
            expected.sort_unstable();
            let mut found: Vec<Vec<u32>> = actual
                .components
                .iter()
                .map(|component| component.nodes.iter().map(|node| node.as_u32()).collect())
                .collect();
            found.sort_unstable();

            prop_assert_eq!(found, expected);
            prop_assert_eq!(actual.node_count(), node_count);
            prop_assert_eq!(
                actual.components.iter().map(|component| component.nodes.len()).sum::<usize>(),
                node_count,
            );

            let projection = actual.condensation_projection();
            prop_assert_eq!(projection.node_count(), actual.components.len());
            for (component_id, component) in actual.components.iter().enumerate() {
                prop_assert_eq!(projection.node_id(component_id as u32), component.nodes[0]);
            }

            let mut condensation = petgraph::graph::DiGraph::<(), ()>::new();
            let condensation_nodes: Vec<_> = (0..projection.node_count())
                .map(|_| condensation.add_node(()))
                .collect();
            for (source, target, _) in projection.edges() {
                condensation.add_edge(
                    condensation_nodes[source as usize],
                    condensation_nodes[target as usize],
                    (),
                );
            }
            prop_assert!(!petgraph::algo::is_cyclic_directed(&condensation));
        }
    }

    #[cfg(feature = "serde")]
    #[test]
    fn decomposition_round_trips_through_json() {
        let mut cpg = CodePropertyGraph::new(Language::Rust);
        let function = cpg.add_node(node(function("f")));
        cfg(&mut cpg, function, function);
        let result = control_flow_sccs(&cpg, function).expect("CFG");

        let encoded = serde_json::to_string(&result).expect("serialize SCC result");
        let decoded: SccDecomposition =
            serde_json::from_str(&encoded).expect("deserialize SCC result");
        assert_eq!(decoded, result);
    }
}
