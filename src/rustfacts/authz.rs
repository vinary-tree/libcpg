//! Missing-authorization findings whose site is guarded by the same
//! check, reached through a different receiver.
//!
//! `analyze_missing_authz` compares guards by their syntax. It reports a
//! mutation as unguarded when most comparable mutations are guarded by a
//! check of one shape and this one is not. Two calls of the same method
//! written through different receivers, `policy.authorize(user)` and
//! `self.policy.authorize(user)`, have different shapes, so a site
//! guarded by the second is reported as lacking the first.
//!
//! The compiler says which definition each call reaches. This module
//! re-reads a guard with each exactly resolved call named by its
//! definition instead of by the spelling of its callee, and sets a
//! finding aside only when a condition at its site then has exactly the
//! shape of a guard its peers carry, with the site on the branch taken
//! when the condition holds, as a peer is.
//!
//! The comparison is stricter than the syntactic one everywhere except
//! the callee of a resolved call. Operators, field accesses and
//! arguments must match; literals and member names are compared by
//! their text; an identifier in a value position matches only when both
//! the graph and the compiler's list of declared variables prove it is
//! the same immutable parameter; a call inside the receiver is part of
//! the shape; and every peer's guard must match, not one. A negated check, a check combined with another condition, a
//! check of another constant, a site on the `else` branch, and a
//! different check are therefore not accepted.
//!
//! Modelled in `formal/rocq/RustFactsAuthzRefute.v` (Z0 to Z6).

use super::resolution::{ResolutionJoin, TypeProperty};
use super::{FactUnit, JoinRefusal, RustUseFacts};
use crate::analysis::bugs::{normalized_kind, CheckFingerprintNode};
use crate::analysis::security::{AuthzAnalysis, AuthzFinding};
use crate::graph::{CpgEdgeKind, CpgNodeKind, DfgEdgeKind, NodeId};
use crate::CodePropertyGraph;

/// Largest guard, in graph nodes, that is re-read. A larger one has no
/// shape and so covers nothing.
const MAX_GUARD_NODES: usize = 1024;

/// One node of a guard, in postorder, as [`guard_shape`] reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardToken {
    /// A call the compiler resolved to exactly one definition.
    /// `operands` counts the children that are part of the shape, which
    /// precede it. Its callee expression is one of them only when it is
    /// more than a path of names (`policy.authorize`,
    /// `self.policy.authorize`), for example when the receiver is itself
    /// a call.
    Resolved {
        /// The definition the call reaches.
        definition: [u8; 16],
        /// Number of children kept in the shape.
        operands: u32,
    },
    /// A call with no attached exact resolution: decided at run time or
    /// per instantiation, or written inside a macro call.
    UnresolvedCall,
    /// A use of an immutable, by-value function parameter, by the
    /// parameter's name, as [`parameter_is_proved`] decides from the
    /// graph and the compiler's list of declared variables.
    Parameter(String),
    /// Any other identifier in a value position: a `let` or pattern
    /// binding, a `mut` parameter, a constant, a name the facts do not
    /// account for. Its value is not known to be the peers', so a shape
    /// containing one never covers.
    UntrackedValue,
    /// The member name of a field access or method call, by its text. It
    /// names no value.
    Name(String),
    /// A literal, by its source text, so `7u32` and `0` differ.
    Literal(String),
    /// Any other node, exactly as the syntactic analysis fingerprints it.
    Syntax(CheckFingerprintNode),
}

/// Whether a guard that peers carry is present at a site.
///
/// `witness` is the shape of one guard at a peer site; `site_guards` are
/// the shapes of the conditions at the site in question. The witness is
/// covered when it contains at least one resolved call, contains no
/// unresolved call and no untracked value, and one of the site's guards
/// has exactly its shape.
#[must_use]
pub fn guard_shape_is_covered(witness: &[GuardToken], site_guards: &[Vec<GuardToken>]) -> bool {
    witness
        .iter()
        .any(|token| matches!(token, GuardToken::Resolved { .. }))
        && !witness.iter().any(|token| {
            matches!(
                token,
                GuardToken::UnresolvedCall | GuardToken::UntrackedValue
            )
        })
        && site_guards.iter().any(|guard| guard.as_slice() == witness)
}

/// Whether a finding is refuted: it expects at least one guard, and every
/// expected guard has at least one witness and all of its witnesses are
/// covered.
///
/// `guards` has one entry per expected guard, listing for each of its
/// witnesses whether [`guard_shape_is_covered`] holds for it. One peer
/// whose guard happens to match is not enough: the guard is expected
/// because many peers carry it, so all of them must agree with the site.
#[must_use]
pub fn every_expected_guard_is_covered(guards: &[Vec<bool>]) -> bool {
    !guards.is_empty()
        && guards
            .iter()
            .all(|witnesses| !witnesses.is_empty() && witnesses.iter().all(|&covered| covered))
}

/// Splits `findings` into those `refutes` accepts and the rest, each in
/// its original order.
#[must_use]
pub fn split_authz_findings(
    findings: Vec<AuthzFinding>,
    refutes: impl FnMut(&AuthzFinding) -> bool,
) -> (Vec<AuthzFinding>, Vec<AuthzFinding>) {
    findings.into_iter().partition(refutes)
}

/// The definition the compiler resolved `call` to, when it attached an
/// exact resolution there.
fn exact_definition(
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    call: NodeId,
) -> Option<[u8; 16]> {
    let found = resolutions.resolution_at(call)?;
    let fact = facts.calls().get(found.fact)?;
    if fact.kind.is_exact() {
        fact.resolved
    } else {
        None
    }
}

/// The non-comment children of `node` in source order, as the syntactic
/// fingerprint orders them.
fn ordered_children(cpg: &CodePropertyGraph, node: NodeId) -> Vec<NodeId> {
    let mut children: Vec<(u32, u32, NodeId)> = cpg
        .ast_children(node)
        .iter()
        .filter_map(|&child| {
            let found = cpg.node(child)?;
            (!matches!(found.kind, CpgNodeKind::Comment { .. })).then_some((
                found.range.start,
                found.range.end,
                child,
            ))
        })
        .collect();
    children.sort_unstable();
    children.into_iter().map(|(_, _, child)| child).collect()
}

/// Whether the subtree at `node` is only a path of names: identifiers,
/// field accesses and `self`. Leaving such a callee out of a shape hides
/// no call.
fn is_path_of_names(cpg: &CodePropertyGraph, node: NodeId) -> bool {
    let mut pending = vec![node];
    let mut visited = 0_usize;
    while let Some(next) = pending.pop() {
        visited += 1;
        if visited > MAX_GUARD_NODES {
            return false;
        }
        let Some(found) = cpg.node(next) else {
            return false;
        };
        match &found.kind {
            CpgNodeKind::Identifier { .. } | CpgNodeKind::MemberAccess { .. } => {}
            CpgNodeKind::Unknown { kind } if &**kind == "self" => {}
            _ => return false,
        }
        pending.extend_from_slice(cpg.ast_children(next));
    }
    true
}

/// The one parameter node every definition-use edge into the identifier
/// at `node` comes from. `None` when no such edge exists, when one comes
/// from anything else (a `let` binding, an assignment, a constant), or
/// when they come from more than one parameter.
fn only_parameter_definition(cpg: &CodePropertyGraph, node: NodeId) -> Option<NodeId> {
    let mut parameter = None;
    for edge in cpg.incoming_edges(node) {
        if !matches!(
            edge.kind,
            CpgEdgeKind::DataFlow(DfgEdgeKind::DefUse | DfgEdgeKind::ReachingDef)
        ) {
            continue;
        }
        let source = cpg.node(edge.source)?;
        if !matches!(source.kind, CpgNodeKind::Parameter { .. })
            || parameter.is_some_and(|known| known != edge.source)
        {
            return None;
        }
        parameter = Some(edge.source);
    }
    parameter
}

/// What is known about an identifier that might be a function parameter.
/// [`parameter_is_proved`] decides from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParameterEvidence {
    /// Every definition-use edge of the graph into the identifier comes
    /// from one parameter node.
    pub graph_traces_it_to_one_parameter: bool,
    /// Calls and variables the driver saw in the file but could not
    /// record. Not zero means the list of declared variables may be
    /// missing one.
    pub unrecorded_candidates: u64,
    /// Variables of the identifier's name the compiler declares within
    /// the enclosing function's text, closures included.
    pub variables_of_that_name: usize,
    /// The one such variable is bound where the parameter node starts:
    /// it is the parameter, and nothing (`mut`, a pattern) precedes its
    /// name.
    pub declared_at_the_parameter_start: bool,
    /// The compiler says the parameter's type is `Copy`.
    pub copy: TypeProperty,
    /// The parsed parameter is `name: T` with `T` a primitive scalar
    /// (`u32`, `bool`, ...) that nothing in the parsed file redeclares.
    pub plain_scalar_type: bool,
    /// The parsed body of the enclosing function holds no item, import
    /// or macro call: nothing in it but `let` variables can bind a name.
    pub body_declares_only_variables: bool,
}

/// Whether an identifier is proved to be an immutable, by-value parameter
/// of the function around it: every condition of [`ParameterEvidence`]
/// holds.
///
/// The syntactic graph alone cannot prove it, since its definition-use
/// edges do not see a binding made by a pattern or a closure parameter.
/// The compiler's list of declared variables does, when it is complete:
/// with exactly one variable of the name in the function, nothing can
/// shadow the parameter, provided the body holds no item or import
/// (`const user`, `use X as user`), which bind names without being
/// variables. A parameter that is not `mut` can be neither reassigned
/// nor mutably borrowed, and a primitive scalar holds no reference
/// through which it could change.
#[must_use]
pub fn parameter_is_proved(evidence: ParameterEvidence) -> bool {
    evidence.graph_traces_it_to_one_parameter
        && evidence.unrecorded_candidates == 0
        && evidence.variables_of_that_name == 1
        && evidence.declared_at_the_parameter_start
        && matches!(evidence.copy, TypeProperty::Holds)
        && evidence.plain_scalar_type
        && evidence.body_declares_only_variables
}

/// The primitive scalar types: values that hold no reference.
const SCALAR_TYPES: [&str; 16] = [
    "bool", "char", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f32", "f64",
];

/// The source text of `node`.
fn text_of<'source>(cpg: &CodePropertyGraph, source: &'source str, node: NodeId) -> &'source str {
    cpg.node(node)
        .and_then(|found| source.get(found.range.start as usize..found.range.end as usize))
        .unwrap_or("")
}

/// The identifier a piece of text starts with, `r#` dropped.
fn leading_name(text: &str) -> &str {
    let text = plain_name(text);
    let end = text
        .find(|character: char| !(character.is_alphanumeric() || character == '_'))
        .unwrap_or(text.len());
    &text[..end]
}

/// Whether `name` occurs in `text` as a whole word.
fn names_word(text: &str, name: &str) -> bool {
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    text.match_indices(name).any(|(start, _)| {
        !text[..start].chars().next_back().is_some_and(is_word)
            && !text[start + name.len()..]
                .chars()
                .next()
                .is_some_and(is_word)
    })
}

/// Whether the body of `function` declares nothing but `let` variables.
///
/// Read from the parsed tree, not from text: every node under the
/// function's block is inspected, and the body is refused when one is an
/// import, a macro call (which could expand to anything), a nested
/// function, a type or module, a `const` or `static`, any other item or
/// declaration the frontend keeps under its grammar name, or a parse
/// error. Each of those can bind a name without declaring a variable, so
/// the compiler's variable list would not show it.
pub(super) fn body_declares_only_variables(
    cpg: &CodePropertyGraph,
    source: &str,
    function: NodeId,
) -> bool {
    let Some(&body) = cpg.ast_children(function).iter().find(|&&child| {
        cpg.node(child)
            .is_some_and(|found| matches!(found.kind, CpgNodeKind::Block { .. }))
    }) else {
        return false;
    };
    cpg.ast_descendants(body).into_iter().all(|node| {
        let Some(found) = cpg.node(node) else {
            return false;
        };
        match &found.kind {
            CpgNodeKind::Import { .. }
            | CpgNodeKind::Macro { .. }
            | CpgNodeKind::Function { .. }
            | CpgNodeKind::Struct { .. }
            | CpgNodeKind::Enum { .. }
            | CpgNodeKind::Trait { .. }
            | CpgNodeKind::Impl { .. }
            | CpgNodeKind::Class { .. }
            // The Rust frontend makes this node for a type alias item
            // only, whatever visibility it is written with.
            | CpgNodeKind::TypeAnnotation { .. }
            | CpgNodeKind::Module { .. }
            | CpgNodeKind::Attribute { .. }
            | CpgNodeKind::Error { .. } => false,
            // `let x`, as opposed to `const X` and `static X`, which the
            // frontend also records as variables.
            CpgNodeKind::Variable { .. } => leading_name(text_of(cpg, source, node)) == "let",
            CpgNodeKind::Unknown { kind } => {
                !(kind.ends_with("_item")
                    || kind.ends_with("_declaration")
                    || kind.contains("macro"))
            }
            _ => true,
        }
    })
}

/// Whether the parameter node `parameter` is written `name: T` with `T`
/// a primitive scalar that nothing in the file redeclares.
///
/// Read from the parsed tree. The parameter must have exactly one child
/// besides its name, and the grammar must have recognised it as a
/// primitive type, which rules out `mut`, a reference, a pointer and any
/// named type. The file must then hold no parse error, no module, no
/// type, alias or generic parameter of that name, no import or `extern
/// crate` that mentions the name or is a glob, and no macro call outside
/// a function body or in a function that encloses the parameter, which
/// could declare one unseen.
pub(super) fn is_plain_scalar_parameter(
    cpg: &CodePropertyGraph,
    source: &str,
    parameter: NodeId,
) -> bool {
    let mut written = None;
    for &child in cpg.ast_children(parameter) {
        match cpg.node(child).map(|found| &found.kind) {
            Some(CpgNodeKind::Identifier { .. } | CpgNodeKind::Comment { .. }) => {}
            Some(CpgNodeKind::Unknown { kind })
                if &**kind == "primitive_type" && written.is_none() =>
            {
                written = Some(text_of(cpg, source, child));
            }
            _ => return false,
        }
    }
    let Some(scalar) = written.filter(|written| SCALAR_TYPES.contains(written)) else {
        return false;
    };
    let enclosing = cpg.ast_ancestors(parameter);
    cpg.nodes().all(|found| {
        let text = || text_of(cpg, source, found.id);
        match &found.kind {
            CpgNodeKind::Error { .. } | CpgNodeKind::Module { .. } => false,
            CpgNodeKind::Struct { name }
            | CpgNodeKind::Enum { name }
            | CpgNodeKind::Trait { name }
            | CpgNodeKind::Class { name, .. } => plain_name(name) != scalar,
            // A type alias item, whatever visibility it is written with.
            CpgNodeKind::TypeAnnotation { type_info } => plain_name(&type_info.name) != scalar,
            CpgNodeKind::Import { .. } => {
                !names_word(text(), scalar)
                    && !cpg.ast_descendants(found.id).into_iter().any(|inner| {
                        cpg.node(inner).is_some_and(|inner| {
                            matches!(&inner.kind, CpgNodeKind::Unknown { kind } if &**kind == "use_wildcard")
                        })
                    })
            }
            // A macro call may declare anything in the scope it is
            // written in. It is harmless only inside a function that
            // does not enclose the parameter: what it declares there is
            // not in scope here.
            CpgNodeKind::Macro { .. } => {
                let mut functions = cpg.ast_ancestors(found.id).into_iter().filter(|&ancestor| {
                    cpg.node(ancestor)
                        .is_some_and(|outer| matches!(outer.kind, CpgNodeKind::Function { .. }))
                });
                let mut inside_a_function = false;
                functions.all(|function| {
                    inside_a_function = true;
                    !enclosing.contains(&function)
                }) && inside_a_function
            }
            CpgNodeKind::Unknown { kind } => match &**kind {
                "type_parameter" | "const_parameter" | "constrained_type_parameter"
                | "optional_type_parameter" => leading_name(text()) != scalar,
                "extern_crate_declaration" => !names_word(text(), scalar),
                other if other.ends_with("_item") => !cpg.ast_children(found.id).iter().any(|&child| {
                    matches!(
                        cpg.node(child).map(|inner| &inner.kind),
                        Some(CpgNodeKind::Identifier { name, .. }) if plain_name(name) == scalar
                    )
                }),
                _ => true,
            },
            _ => true,
        }
    })
}

/// A name without the raw-identifier prefix, so `r#user` and `user` are
/// the same variable.
fn plain_name(name: &str) -> &str {
    name.strip_prefix("r#").unwrap_or(name)
}

/// Gathers [`ParameterEvidence`] for the identifier `name` at `node` and
/// decides it.
fn is_immutable_parameter(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
    source: &str,
    node: NodeId,
    name: &str,
) -> bool {
    let Some(parameter) = only_parameter_definition(cpg, node) else {
        return false;
    };
    let Some(parameter_node) = cpg.node(parameter) else {
        return false;
    };
    let parameter_start = parameter_node.range.start as usize;
    let Some(function) = cpg.ast_ancestors(node).into_iter().find_map(|ancestor| {
        cpg.node(ancestor)
            .filter(|found| matches!(found.kind, CpgNodeKind::Function { .. }))
    }) else {
        return false;
    };
    let (function_start, function_end) =
        (function.range.start as usize, function.range.end as usize);
    let mut declarations = facts.local_types().iter().filter(|local| {
        function_start <= local.declaration_start
            && local.declaration_end <= function_end
            && source
                .get(local.declaration_start..local.declaration_end)
                .is_some_and(|declared| plain_name(declared) == plain_name(name))
    });
    let first = declarations.next();
    let variables_of_that_name = first.iter().count() + declarations.count();
    let Some(declaration) = first else {
        return false;
    };
    parameter_is_proved(ParameterEvidence {
        graph_traces_it_to_one_parameter: true,
        unrecorded_candidates: facts.resolution_excluded(),
        variables_of_that_name,
        declared_at_the_parameter_start: declaration.declaration_start == parameter_start,
        copy: declaration.copy,
        plain_scalar_type: is_plain_scalar_parameter(cpg, source, parameter),
        body_declares_only_variables: body_declares_only_variables(cpg, source, function.id),
    })
}

/// Whether the identifier at `node` is the member name of the field
/// access or method call that is its parent.
fn is_member_name(cpg: &CodePropertyGraph, node: NodeId, name: &str) -> bool {
    cpg.ast_parent(node).is_some_and(|parent| {
        cpg.node(parent).is_some_and(
            |found| matches!(&found.kind, CpgNodeKind::MemberAccess { member } if &**member == name),
        ) && ordered_children(cpg, parent).last() == Some(&node)
    })
}

/// The shape of the guard rooted at `root`: its nodes in postorder, with
/// each exactly resolved call named by its definition.
///
/// The callee expression of a resolved call is left out when it is only
/// a path of names. Identifiers and literals are named as
/// [`GuardToken`] describes, using the variables the compiler declared
/// (`facts`) to decide what an identifier is; every other node as the
/// syntactic analysis names it.
///
/// `None` when the guard has more than 1024 nodes, names
/// a node the graph does not hold, or the graph carries no source text
/// to read a literal from.
#[must_use]
pub fn guard_shape(
    cpg: &CodePropertyGraph,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    root: NodeId,
) -> Option<Vec<GuardToken>> {
    enum Frame {
        Enter(NodeId),
        Exit(GuardToken),
    }
    let source = cpg.source_code()?;
    let mut shape = Vec::new();
    let mut stack = vec![Frame::Enter(root)];
    let mut entered = 0_usize;
    while let Some(frame) = stack.pop() {
        match frame {
            Frame::Exit(token) => shape.push(token),
            Frame::Enter(node) => {
                entered += 1;
                if entered > MAX_GUARD_NODES {
                    return None;
                }
                let found = cpg.node(node)?;
                let mut children = ordered_children(cpg, node);
                let token = match &found.kind {
                    CpgNodeKind::Call { .. } => match exact_definition(resolutions, facts, node) {
                        Some(definition) => {
                            // The first child in source order is the callee
                            // expression (`policy.authorize`).
                            if children
                                .first()
                                .is_some_and(|&callee| is_path_of_names(cpg, callee))
                            {
                                children.remove(0);
                            }
                            GuardToken::Resolved {
                                definition,
                                operands: u32::try_from(children.len()).ok()?,
                            }
                        }
                        None => {
                            children.clear();
                            GuardToken::UnresolvedCall
                        }
                    },
                    CpgNodeKind::Identifier { name, .. } if children.is_empty() => {
                        if is_immutable_parameter(cpg, facts, source, node, name) {
                            GuardToken::Parameter(plain_name(name).to_owned())
                        } else if is_member_name(cpg, node, name) {
                            GuardToken::Name(name.to_string())
                        } else {
                            GuardToken::UntrackedValue
                        }
                    }
                    CpgNodeKind::Literal { .. } if children.is_empty() => GuardToken::Literal(
                        source
                            .get(found.range.start as usize..found.range.end as usize)?
                            .to_owned(),
                    ),
                    _ => GuardToken::Syntax(CheckFingerprintNode {
                        kind: normalized_kind(cpg, node, 0).ok()?,
                        child_count: u32::try_from(children.len()).ok()?,
                    }),
                };
                stack.push(Frame::Exit(token));
                stack.extend(children.into_iter().rev().map(Frame::Enter));
            }
        }
    }
    Some(shape)
}

/// The block that runs when `condition` holds: the first block of the
/// `if` or `while` whose condition it is. `None` when `condition` is in
/// no such position, as a call statement whose answer is discarded is
/// not.
fn block_run_when_true(cpg: &CodePropertyGraph, condition: NodeId) -> Option<NodeId> {
    let parent = cpg.ast_parent(condition)?;
    let found = cpg.node(parent)?;
    if !matches!(found.kind, CpgNodeKind::If | CpgNodeKind::While) {
        return None;
    }
    let children = ordered_children(cpg, parent);
    if children.first() != Some(&condition) {
        return None;
    }
    children.into_iter().skip(1).find(|&child| {
        cpg.node(child)
            .is_some_and(|node| matches!(node.kind, CpgNodeKind::Block { .. }))
    })
}

/// Whether `site` runs only when `condition` holds: it lies in the block
/// that the `if` or `while` of `condition` runs on a true answer. A site
/// in the `else` branch, or after an early return, does not.
fn runs_when_true(cpg: &CodePropertyGraph, condition: NodeId, site: NodeId) -> bool {
    block_run_when_true(cpg, condition)
        .is_some_and(|block| cpg.ast_ancestors(site).contains(&block))
}

/// The conditions `site` is control dependent on, directly or through
/// one of its syntactic ancestors, and on whose true branch it lies.
fn conditions_of(cpg: &CodePropertyGraph, site: NodeId) -> Vec<NodeId> {
    let ancestors = cpg.ast_ancestors(site);
    let mut guards: Vec<NodeId> = ancestors
        .iter()
        .copied()
        .chain(core::iter::once(site))
        .flat_map(|dependent| {
            cpg.incoming_edges(dependent)
                .filter(|edge| matches!(edge.kind, CpgEdgeKind::ControlDependence))
                .map(|edge| edge.source)
        })
        .filter(|&guard| runs_when_true(cpg, guard, site))
        .collect();
    guards.sort_unstable();
    guards.dedup();
    guards
}

/// Splits `findings` into those refuted by resolved guard calls and those
/// that remain, each in its original order.
///
/// A finding is refuted when [`every_expected_guard_is_covered`] holds
/// for it. A witness of an expected guard is covered only when one of
/// the finding's peer sites lies on its true branch and
/// [`guard_shape_is_covered`] holds for it against the shapes of the
/// conditions on whose true branch the finding's site lies. Every
/// witness of every expected guard must be.
#[must_use]
pub fn split_by_resolved_guards(
    cpg: &CodePropertyGraph,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
    findings: Vec<AuthzFinding>,
) -> (Vec<AuthzFinding>, Vec<AuthzFinding>) {
    split_authz_findings(findings, |finding| {
        let site_guards: Vec<Vec<GuardToken>> = conditions_of(cpg, finding.site)
            .into_iter()
            .filter_map(|guard| guard_shape(cpg, resolutions, facts, guard))
            .collect();
        let guards: Vec<Vec<bool>> = finding
            .expected_guards
            .iter()
            .map(|guard| {
                finding
                    .guard_witnesses
                    .get(guard)
                    .map(|witnesses| {
                        witnesses
                            .iter()
                            .map(|&witness| {
                                finding
                                    .peer_sites
                                    .iter()
                                    .any(|&peer| runs_when_true(cpg, witness, peer))
                                    && guard_shape(cpg, resolutions, facts, witness).is_some_and(
                                        |shape| guard_shape_is_covered(&shape, &site_guards),
                                    )
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect();
        every_expected_guard_is_covered(&guards)
    })
}

/// A missing-authorization analysis refined for one compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefinedAuthzAnalysis {
    unit: FactUnit,
    analysis: AuthzAnalysis,
    refuted: Vec<AuthzFinding>,
}

impl RefinedAuthzAnalysis {
    /// The compilation this result is valid for.
    #[must_use]
    pub fn unit(&self) -> &FactUnit {
        &self.unit
    }

    /// The analysis with the refuted findings removed from its findings.
    /// Everything else in it is unchanged.
    #[must_use]
    pub fn analysis(&self) -> &AuthzAnalysis {
        &self.analysis
    }

    /// Findings the syntactic analysis made whose site lies on the true
    /// branch of a condition of exactly the shape of each guard it was
    /// expected to carry, once resolved calls are named by their
    /// definitions. They are not in [`Self::analysis`].
    #[must_use]
    pub fn refuted_by_resolved_guards(&self) -> &[AuthzFinding] {
        &self.refuted
    }
}

/// Sets aside the findings of `analysis` that
/// [`split_by_resolved_guards`] refutes.
///
/// A finding set aside is one whose site runs only when a condition
/// holds that has the shape of its peers' guard, see [`guard_shape`]. It
/// is not proved authorised: parameters are compared by name, not by
/// what the caller passes, and the check itself is not analysed.
///
/// Refused when the graph does not carry the source text the facts
/// describe, and with [`JoinRefusal::SourceMismatch`] when `resolutions`
/// was not joined from the same compilation as `facts`.
pub fn refine_authz_with_resolutions(
    cpg: &CodePropertyGraph,
    mut analysis: AuthzAnalysis,
    resolutions: &ResolutionJoin,
    facts: &RustUseFacts,
) -> Result<RefinedAuthzAnalysis, JoinRefusal> {
    super::closures::checked_source(cpg, facts.unit())?;
    if resolutions.unit() != facts.unit() {
        return Err(JoinRefusal::SourceMismatch);
    }
    let (refuted, kept) = split_by_resolved_guards(
        cpg,
        resolutions,
        facts,
        core::mem::take(&mut analysis.findings),
    );
    analysis.findings = kept;
    Ok(RefinedAuthzAnalysis {
        unit: facts.unit().clone(),
        analysis,
        refuted,
    })
}
