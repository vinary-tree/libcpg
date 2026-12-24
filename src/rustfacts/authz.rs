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
    /// The parameter's written type is a primitive scalar (`u32`, `bool`,
    /// ...) and the file declares nothing else by that name.
    pub plain_scalar_type: bool,
    /// The enclosing function's body declares no item, import or macro
    /// call: nothing in it but variables can bind a name.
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
const SCALAR_TYPES: [&str; 17] = [
    "bool", "char", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f32", "f64", "()",
];

/// Words that introduce something other than a variable in a block.
const ITEM_WORDS: [&str; 13] = [
    "use",
    "const",
    "static",
    "fn",
    "mod",
    "extern",
    "impl",
    "enum",
    "struct",
    "trait",
    "union",
    "type",
    "macro_rules",
];

/// Words after which a name is being declared as a type.
const TYPE_DECLARING_WORDS: [&str; 5] = ["type", "struct", "enum", "union", "trait"];

/// Words after which `Name<...>` or `<...>` declares generic parameters.
const GENERIC_DECLARING_WORDS: [&str; 7] =
    ["fn", "struct", "enum", "union", "trait", "type", "impl"];

/// Splits Rust text into tokens: identifiers and numbers, `->`, `=>`,
/// and single punctuation characters. White space and comments (nested
/// block comments included) are dropped, a raw identifier loses its
/// `r#`, and a string or character literal becomes the one token `""`,
/// so that no word in a comment or a literal is taken for code and no
/// comment can sit unseen between two words.
///
/// `None` when a comment or literal is not closed.
fn words(text: &str) -> Option<Vec<String>> {
    let characters: Vec<char> = text.chars().collect();
    let is_word = |character: char| character.is_alphanumeric() || character == '_';
    let mut found = Vec::new();
    let mut index = 0_usize;
    // Skips a string body that starts after its opening quote and ends at
    // a quote followed by `hashes` hash signs. Returns the index after it.
    let skip_string = |mut at: usize, hashes: usize, escapes: bool| -> Option<usize> {
        loop {
            match *characters.get(at)? {
                '\\' if escapes => at += 2,
                '"' if (1..=hashes).all(|offset| characters.get(at + offset) == Some(&'#')) => {
                    return Some(at + 1 + hashes);
                }
                _ => at += 1,
            }
        }
    };
    while let Some(&character) = characters.get(index) {
        let next = characters.get(index + 1).copied();
        match character {
            _ if character.is_whitespace() => index += 1,
            '/' if next == Some('/') => {
                while characters.get(index).is_some_and(|&inner| inner != '\n') {
                    index += 1;
                }
            }
            '/' if next == Some('*') => {
                let mut depth = 1_usize;
                index += 2;
                while depth > 0 {
                    match (*characters.get(index)?, characters.get(index + 1).copied()) {
                        ('/', Some('*')) => {
                            depth += 1;
                            index += 2;
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            index += 2;
                        }
                        _ => index += 1,
                    }
                }
            }
            '"' => {
                index = skip_string(index + 1, 0, true)?;
                found.push("\"\"".to_owned());
            }
            '\'' => {
                // A character literal is `'x'` or starts with an escape;
                // anything else is a lifetime, kept as `'` and its name.
                if next == Some('\\') {
                    index += 2;
                    while *characters.get(index)? != '\'' {
                        index += if characters[index] == '\\' { 2 } else { 1 };
                    }
                    index += 1;
                    found.push("\"\"".to_owned());
                } else if characters.get(index + 2) == Some(&'\'') {
                    index += 3;
                    found.push("\"\"".to_owned());
                } else {
                    index += 1;
                    found.push("'".to_owned());
                }
            }
            _ if is_word(character) => {
                let start = index;
                while characters.get(index).is_some_and(|&inner| is_word(inner)) {
                    index += 1;
                }
                let word: String = characters[start..index].iter().collect();
                let hashes = characters[index..]
                    .iter()
                    .take_while(|&&inner| inner == '#')
                    .count();
                let after_hashes = characters.get(index + hashes).copied();
                match word.as_str() {
                    "b" | "c" if characters.get(index) == Some(&'"') => {
                        index = skip_string(index + 1, 0, true)?;
                        found.push("\"\"".to_owned());
                    }
                    "r" | "br" | "cr" if after_hashes == Some('"') => {
                        index = skip_string(index + hashes + 1, hashes, false)?;
                        found.push("\"\"".to_owned());
                    }
                    "r" if hashes == 1 && after_hashes.is_some_and(is_word) => index += 1,
                    _ => found.push(word),
                }
            }
            '-' | '=' if next == Some('>') => {
                found.push(format!("{character}>"));
                index += 2;
            }
            _ => {
                found.push(character.to_string());
                index += 1;
            }
        }
    }
    Some(found)
}

/// Whether the text of a function body declares nothing but variables:
/// it has no item or import word and no macro call (`name!(`, `name![`,
/// `name!{`), which could expand to one. Text that cannot be split into
/// tokens declares more.
#[must_use]
pub fn body_declares_only_variables(body: &str) -> bool {
    let Some(body) = words(body) else {
        return false;
    };
    !body.iter().any(|word| ITEM_WORDS.contains(&word.as_str()))
        && !body.windows(3).any(|window| {
            window[1] == "!"
                && matches!(window[2].as_str(), "(" | "[" | "{")
                && window[0]
                    .chars()
                    .all(|character| character.is_alphanumeric() || character == '_')
        })
}

/// Whether the written type `written` is a primitive scalar that the
/// text of the file does not declare as anything else.
///
/// Refused when the file has `type u32`, `struct u32` or the like, a
/// generic parameter of that name, an import that names it
/// (`use X as u32`, `use X::u32`), or a glob import, which could bring
/// such a name in unseen. Text that cannot be split into tokens is
/// refused.
#[must_use]
pub fn is_plain_scalar_type(written: &str, file: &str) -> bool {
    let (Some(written), Some(file)) = (words(written), words(file)) else {
        return false;
    };
    let name = match written.as_slice() {
        [name] => name.as_str(),
        [open, close] if open == "(" && close == ")" => "()",
        _ => return false,
    };
    if !SCALAR_TYPES.contains(&name) {
        return false;
    }
    if name == "()" {
        return true;
    }
    let declared_as_type = file
        .windows(2)
        .any(|pair| pair[1] == name && TYPE_DECLARING_WORDS.contains(&pair[0].as_str()));
    if declared_as_type {
        return false;
    }
    // An import (`use`, `extern crate`) that names the scalar, or a glob
    // import, may bind it. A cast (`user as u32`) is not one.
    let mut in_import = false;
    for word in &file {
        match word.as_str() {
            "use" | "extern" => in_import = true,
            ";" => in_import = false,
            "*" if in_import => return false,
            found if in_import && found == name => return false,
            _ => {}
        }
    }
    // A generic parameter list follows `impl` directly, or the name
    // after `fn`, `struct` and the like. Refuse if the scalar's name is
    // declared in one.
    for (index, word) in file.iter().enumerate() {
        if word != "<" {
            continue;
        }
        let declares = index >= 1 && file[index - 1] == "impl"
            || index >= 2 && GENERIC_DECLARING_WORDS.contains(&file[index - 2].as_str());
        if !declares {
            continue;
        }
        let mut depth = 0_usize;
        for (offset, inner) in file[index..].iter().enumerate() {
            match inner.as_str() {
                "<" => depth += 1,
                ">" => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                found
                    if found == name
                        && depth == 1
                        && matches!(file[index + offset - 1].as_str(), "<" | ",") =>
                {
                    return false;
                }
                _ => {}
            }
        }
    }
    true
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
    let (parameter_start, parameter_end) = (
        parameter_node.range.start as usize,
        parameter_node.range.end as usize,
    );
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
    // What is written after the name: `: u32`, `: &mut Session`, ...
    let plain_scalar_type = source
        .get(declaration.declaration_end..parameter_end)
        .and_then(|after_name| after_name.trim_start().strip_prefix(':'))
        .is_some_and(|written| is_plain_scalar_type(written, source));
    let only_variables = source
        .get(function_start..function_end)
        .and_then(|function_text| function_text.split_once('{'))
        .is_some_and(|(_, body)| body_declares_only_variables(body));
    parameter_is_proved(ParameterEvidence {
        graph_traces_it_to_one_parameter: true,
        unrecorded_candidates: facts.resolution_excluded(),
        variables_of_that_name,
        declared_at_the_parameter_start: declaration.declaration_start == parameter_start,
        copy: declaration.copy,
        plain_scalar_type,
        body_declares_only_variables: only_variables,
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
