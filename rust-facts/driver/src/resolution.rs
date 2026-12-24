//! Resolution facts: which definition a call reaches, and which marker
//! traits a variable's type has.
//!
//! The admission rules are pure functions of a few observations so they
//! can be modelled (`formal/rocq/RustFactsResolution.v`, invariants D0 to
//! D4) and tested without a compiler. The scanner below computes the
//! observations from Built MIR and the trait system, and counts every
//! candidate as either emitted or excluded.
//!
//! Two compiler facts shape the scanner:
//!
//! * Impl selection is asked in the calling body's own environment, with
//!   `impl Trait` types left opaque. Revealing them, or asking whether an
//!   async state machine is `Send`, makes the compiler borrow-check the
//!   defining body, which consumes the Built MIR this driver is reading.
//!   Types that would need it are reported as undecided instead.
//! * The higher-level instance resolver refuses a trait's provided method
//!   before code generation. The scanner asks for the selected `impl`
//!   directly and looks the method up in it, so a provided method is
//!   reported as such.

use super::place_use::{UseRows, count_candidate};
use super::structural::{binding_identifier, local_source_range};
use super::{DriverError, SourceSnapshot};
use libcpg_rust_fact_wire::resolution::{
    CALL_BUILTIN, CALL_GENERIC, CALL_INDIRECT, CALL_STATIC, CALL_TRAIT_IMPL, CALL_TRAIT_PROVIDED,
    CALL_UNRESOLVED, CALL_VIRTUAL, CallCandidate, CallResolution, DOES_NOT_HOLD,
    FLAG_CANDIDATES_COMPLETE, FLAG_TARGET_IN_SOURCE, FLAG_TRAIT_METHOD, HOLDS, LocalType,
    NO_DEFINITION, UNDECIDED,
};
use rustc_infer::infer::TyCtxtInferExt;
use rustc_middle::mir;
use rustc_middle::traits::{BuiltinImplSource, ImplSource};
use rustc_middle::ty::{self, GenericArgsRef, TyCtxt, TypeVisitableExt};
use rustc_span::def_id::{DefId, LocalDefId};
use rustc_trait_selection::infer::InferCtxtExt;

/// Most implementations of one trait examined for one call.
pub const IMPL_SCAN_CAP: usize = 4096;
/// Most candidate rows emitted for one call.
pub const CANDIDATE_CAP: usize = 256;

/// What is written in callee position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callee {
    /// A value: a function pointer, or anything that is not a named
    /// function.
    Value,
    /// A compiler intrinsic.
    Intrinsic,
    /// A free function or an inherent method.
    Function,
    /// A method of a trait.
    TraitMethod,
}

/// What the compiler selected to satisfy the trait of a trait method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// Selection was not asked (the callee is not a trait method, or the
    /// call is excluded).
    NotAsked,
    /// One `impl`. `overrides` says whether it defines the method itself
    /// or leaves the body the trait provides.
    Implementation {
        /// The `impl` defines the method.
        overrides: bool,
    },
    /// The built-in implementation of a trait for its `dyn` type.
    Object,
    /// A `where` clause or a bound of the calling body.
    Parameter,
    /// Another implementation the compiler provides itself.
    Builtin,
    /// No selection in the calling body's environment.
    Failed,
}

/// The observations the call rule depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallPredicate {
    /// The call's span is a non-empty range of the admitted source file,
    /// outside any macro expansion.
    pub span_bounded: bool,
    /// What is written in callee position.
    pub callee: Callee,
    /// What the compiler selected.
    pub selection: Selection,
}

/// The kind to emit for a call, or `None` to exclude it. Every call with
/// a bounded span is emitted.
#[must_use]
pub const fn classify_call(predicate: CallPredicate) -> Option<u8> {
    if !predicate.span_bounded {
        return None;
    }
    Some(match predicate.callee {
        Callee::Value => CALL_INDIRECT,
        Callee::Intrinsic => CALL_BUILTIN,
        Callee::Function => CALL_STATIC,
        Callee::TraitMethod => match predicate.selection {
            Selection::Implementation { overrides: true } => CALL_TRAIT_IMPL,
            Selection::Implementation { overrides: false } => CALL_TRAIT_PROVIDED,
            Selection::Object => CALL_VIRTUAL,
            Selection::Parameter => CALL_GENERIC,
            Selection::Builtin => CALL_BUILTIN,
            Selection::NotAsked | Selection::Failed => CALL_UNRESOLVED,
        },
    })
}

/// Whether the candidate rows of a call may be flagged as every visible
/// implementation: the call is open, the scan was not cut short, and each
/// of the `visible` distinct definitions was emitted.
#[must_use]
pub const fn candidates_complete(
    kind: u8,
    visible: usize,
    emitted: usize,
    truncated: bool,
) -> bool {
    matches!(kind, CALL_VIRTUAL | CALL_GENERIC) && !truncated && emitted == visible
}

/// A three-valued answer of the trait system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The property holds.
    Yes,
    /// The property does not hold in the body's environment.
    No,
    /// The compiler's answer was ambiguous.
    Unknown,
}

/// The observations the variable type rule depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTypePredicate {
    /// The variable's binding is a non-empty range of the admitted source
    /// file, outside any macro expansion.
    pub declaration_bounded: bool,
    /// The type can be decided at the Built-MIR phase: it involves no
    /// `impl Trait` type and no async state machine.
    pub decidable: bool,
    /// The type is `Copy`.
    pub copy: bool,
    /// The type is `Send`.
    pub send: Answer,
    /// The type is `Sync`.
    pub sync: Answer,
    /// A value of the type needs dropping.
    pub needs_drop: bool,
}

const fn code(holds: bool) -> u8 {
    if holds { HOLDS } else { DOES_NOT_HOLD }
}

const fn answer_code(answer: Answer) -> u8 {
    match answer {
        Answer::Yes => HOLDS,
        Answer::No => DOES_NOT_HOLD,
        Answer::Unknown => UNDECIDED,
    }
}

/// The four codes to emit for a variable (`Copy`, `Send`, `Sync`, needs
/// dropping), or `None` to exclude it. An undecidable type is emitted
/// with every code undecided, whatever the other observations say.
#[must_use]
pub const fn classify_local_type(predicate: LocalTypePredicate) -> Option<[u8; 4]> {
    if !predicate.declaration_bounded {
        return None;
    }
    if !predicate.decidable {
        return Some([UNDECIDED; 4]);
    }
    Some([
        code(predicate.copy),
        answer_code(predicate.send),
        answer_code(predicate.sync),
        code(predicate.needs_drop),
    ])
}

/// A definition and the byte range of its name in the admitted source.
pub type LocatedDefinition = ([u8; 16], (u64, u64));

/// The one definition a call reaches, with the range of its name when it
/// is written in the admitted source file.
pub type ReachedDefinition = ([u8; 16], Option<(u64, u64)>);

/// What the scanner observed about one emitted call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallObservation {
    /// The body containing the call.
    pub body: u32,
    /// The basic block the call ends.
    pub basic_block: u32,
    /// The kind [`classify_call`] returned.
    pub kind: u8,
    /// The name written at the call is a trait's method.
    pub trait_method: bool,
    /// The definition named at the call, or [`NO_DEFINITION`] for a value.
    pub declared: [u8; 16],
    /// The definition the scan found reached, with the range of its name
    /// when it is written in the admitted source file.
    pub reached: Option<ReachedDefinition>,
    /// The call expression's range.
    pub call: (u64, u64),
}

/// The row for an emitted call, without candidates. The reached
/// definition and its range are carried only by an exact kind.
#[must_use]
pub const fn call_row(observation: CallObservation) -> CallResolution {
    let mut row = CallResolution {
        body: observation.body,
        basic_block: observation.basic_block,
        source_id: 0,
        kind: observation.kind,
        flags: if observation.trait_method {
            FLAG_TRAIT_METHOD
        } else {
            0
        },
        candidates: 0,
        declared: observation.declared,
        resolved: NO_DEFINITION,
        call_start: observation.call.0,
        call_end: observation.call.1,
        target_start: 0,
        target_end: 0,
    };
    if let (true, Some((definition, range))) = (row.is_exact(), observation.reached) {
        row.resolved = definition;
        if let Some((start, end)) = range {
            row.flags |= FLAG_TARGET_IN_SOURCE;
            row.target_start = start;
            row.target_end = end;
        }
    }
    row
}

pub(crate) fn definition_hash(tcx: TyCtxt<'_>, definition: DefId) -> [u8; 16] {
    let path = tcx.def_path_hash(definition);
    let mut hash = [0; 16];
    hash[..8].copy_from_slice(&path.stable_crate_id().as_u64().to_le_bytes());
    hash[8..].copy_from_slice(&path.local_hash().as_u64().to_le_bytes());
    hash
}

/// The range a consumer joins a definition on: the name of a function or
/// method, or the whole expression of a closure. `None` when the
/// definition is not written in the admitted source file.
pub(crate) fn definition_range(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    definition: DefId,
) -> Option<(u64, u64)> {
    let local = definition.as_local()?;
    let span = if tcx.is_closure_like(definition) {
        let header = tcx.hir_span(tcx.local_def_id_to_hir_id(local));
        header.to(tcx.hir_body_owned_by(local).value.span)
    } else {
        tcx.def_ident_span(definition)?
    };
    local_source_range(tcx, snapshot, span).filter(|(start, end)| start < end)
}

/// Asks the compiler which implementation satisfies the trait of
/// `method` for these generic arguments, in the environment of `owner`.
/// Returns the selection and, when exactly one definition is reached, that
/// definition.
fn select<'tcx>(
    tcx: TyCtxt<'tcx>,
    owner: LocalDefId,
    trait_id: DefId,
    method: DefId,
    args: GenericArgsRef<'tcx>,
) -> (Selection, Option<DefId>) {
    let typing_env = ty::TypingEnv::non_body_analysis(tcx, owner);
    let Ok(args) = tcx.try_normalize_erasing_regions(typing_env, ty::Unnormalized::new_wip(args))
    else {
        return (Selection::Failed, None);
    };
    if args.has_non_region_infer() || args.references_error() {
        return (Selection::Failed, None);
    }
    let trait_ref = ty::TraitRef::from_assoc(tcx, trait_id, args);
    match tcx.codegen_select_candidate(typing_env.as_query_input(trait_ref)) {
        Ok(ImplSource::UserDefined(selected)) => {
            match tcx
                .impl_item_implementor_ids(selected.impl_def_id)
                .get(&method)
            {
                Some(item) => (Selection::Implementation { overrides: true }, Some(*item)),
                None => (Selection::Implementation { overrides: false }, Some(method)),
            }
        }
        Ok(ImplSource::Param(_)) => (Selection::Parameter, None),
        Ok(ImplSource::Builtin(BuiltinImplSource::Object(_), _)) => (Selection::Object, None),
        Ok(ImplSource::Builtin(..)) => {
            // Calling a closure goes through the compiler's own `Fn`
            // implementation for the closure type; the definition reached
            // is the closure.
            match args.type_at(0).peel_refs().kind() {
                ty::Closure(closure, _) => (
                    Selection::Implementation { overrides: true },
                    Some(*closure),
                ),
                _ => (Selection::Builtin, None),
            }
        }
        Err(_) => (Selection::Failed, None),
    }
}

/// The definitions of `method` in the implementations of `trait_id` the
/// compiler can see, as `(definition hash, name range)` ordered by range,
/// and whether that list is every visible implementation.
fn candidate_definitions(
    tcx: TyCtxt<'_>,
    snapshot: &SourceSnapshot,
    trait_id: DefId,
    method: DefId,
    kind: u8,
) -> Result<(Vec<LocatedDefinition>, bool), DriverError> {
    let mut truncated = false;
    let mut outside = false;
    let mut definitions: Vec<([u8; 16], DefId)> = Vec::new();
    for (count, implementation) in tcx.all_impls(trait_id).enumerate() {
        if count == IMPL_SCAN_CAP {
            truncated = true;
            break;
        }
        // An implementation in another crate is never in the admitted
        // file; it only makes the list incomplete.
        if !implementation.is_local() {
            outside = true;
            continue;
        }
        let definition = tcx
            .impl_item_implementor_ids(implementation)
            .get(&method)
            .copied()
            .unwrap_or(method);
        definitions
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        definitions.push((definition_hash(tcx, definition), definition));
    }
    definitions.sort_unstable_by_key(|(hash, _)| *hash);
    definitions.dedup_by_key(|(hash, _)| *hash);
    let visible = definitions.len();
    let mut emitted = Vec::new();
    emitted
        .try_reserve(visible.min(CANDIDATE_CAP))
        .map_err(|_| DriverError::ResourceLimit)?;
    for (hash, definition) in definitions {
        let Some(range) = definition_range(tcx, snapshot, definition) else {
            continue;
        };
        if emitted.len() == CANDIDATE_CAP {
            truncated = true;
            break;
        }
        emitted.push((hash, range));
    }
    emitted.sort_unstable_by_key(|(hash, range)| (*range, *hash));
    let complete = candidates_complete(kind, visible, emitted.len(), truncated || outside);
    Ok((emitted, complete))
}

/// Counts one call terminator in the current body's resolution ledger
/// and, when its span is admitted, appends its row and its candidates.
///
/// Kept out of line so the scan loop's frame stays inside the 64 KiB stack
/// the site profile is qualified for.
#[inline(never)]
pub(crate) fn record_call<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    owner: LocalDefId,
    rows: &mut UseRows,
    terminator: &mir::Terminator<'tcx>,
    (body, basic_block): (u32, u32),
) -> Result<(), DriverError> {
    let mir::TerminatorKind::Call { func, .. } = &terminator.kind else {
        return Ok(());
    };
    let range = local_source_range(tcx, snapshot, terminator.source_info.span)
        .filter(|(start, end)| start < end);
    let named = func
        .constant()
        .and_then(|constant| match constant.const_.ty().kind() {
            // The arguments sit under a binder that is empty for a
            // callee named in a body.
            ty::FnDef(definition, args) => Some((*definition, args.no_bound_vars())),
            _ => None,
        });
    let mut selection = Selection::NotAsked;
    let mut reached = None;
    let mut trait_of_method = None;
    let callee = match named {
        None => Callee::Value,
        Some((definition, _)) if tcx.intrinsic(definition).is_some() => Callee::Intrinsic,
        Some((definition, args)) => match tcx.trait_of_assoc(definition) {
            None => {
                reached = Some(definition);
                Callee::Function
            }
            Some(trait_id) => {
                trait_of_method = Some(trait_id);
                // Selection is asked only for calls that will be emitted.
                if range.is_some() {
                    (selection, reached) = match args {
                        Some(args) => select(tcx, owner, trait_id, definition, args),
                        None => (Selection::Failed, None),
                    };
                }
                Callee::TraitMethod
            }
        },
    };
    let kind = classify_call(CallPredicate {
        span_bounded: range.is_some(),
        callee,
        selection,
    });
    let ledger = rows
        .resolution
        .ledgers
        .last_mut()
        .ok_or(DriverError::StructuralEncoding)?;
    *ledger = count_candidate(*ledger, kind.is_some()).ok_or(DriverError::ResourceLimit)?;
    let (Some(kind), Some((call_start, call_end))) = (kind, range) else {
        return Ok(());
    };
    let mut row = call_row(CallObservation {
        body,
        basic_block,
        kind,
        trait_method: trait_of_method.is_some(),
        declared: named.map_or(NO_DEFINITION, |(definition, _)| {
            definition_hash(tcx, definition)
        }),
        reached: reached.map(|definition| {
            (
                definition_hash(tcx, definition),
                definition_range(tcx, snapshot, definition),
            )
        }),
        call: (call_start, call_end),
    });
    if let (true, Some(trait_id), Some((method, _))) = (row.is_open(), trait_of_method, named) {
        let (candidates, complete) = candidate_definitions(tcx, snapshot, trait_id, method, kind)?;
        if complete {
            row.flags |= FLAG_CANDIDATES_COMPLETE;
        }
        row.candidates = u16::try_from(candidates.len()).map_err(|_| DriverError::ResourceLimit)?;
        rows.resolution
            .candidates
            .try_reserve(candidates.len())
            .map_err(|_| DriverError::ResourceLimit)?;
        for (index, (definition, (target_start, target_end))) in candidates.into_iter().enumerate()
        {
            rows.resolution.candidates.push(CallCandidate {
                body,
                basic_block,
                index: u32::try_from(index).map_err(|_| DriverError::ResourceLimit)?,
                source_id: 0,
                definition,
                target_start,
                target_end,
            });
        }
    }
    rows.resolution
        .calls
        .try_reserve(1)
        .map_err(|_| DriverError::ResourceLimit)?;
    rows.resolution.calls.push(row);
    Ok(())
}

fn answer(result: rustc_middle::traits::EvaluationResult) -> Answer {
    if result.must_apply_modulo_regions() {
        Answer::Yes
    } else if result.may_apply() {
        Answer::Unknown
    } else {
        Answer::No
    }
}

/// Counts every variable written in the source of `mir` in the current
/// body's resolution ledger and appends a type row for each admitted one.
/// `count` is called once per variable and enforces the scan's overall
/// candidate bound.
#[inline(never)]
pub(crate) fn record_local_types<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    owner: LocalDefId,
    mir: &mir::Body<'tcx>,
    rows: &mut UseRows,
    body: u32,
    mut count: impl FnMut() -> Result<(), DriverError>,
) -> Result<(), DriverError> {
    let typing_env = ty::TypingEnv::non_body_analysis(tcx, owner);
    let send_trait = tcx.get_diagnostic_item(rustc_span::sym::Send);
    let sync_trait = tcx.lang_items().sync_trait();
    for (local, declaration) in mir.local_decls.iter_enumerated() {
        if !declaration.is_user_variable() {
            continue;
        }
        count()?;
        let declaration_range = local_source_range(tcx, snapshot, declaration.source_info.span)
            .filter(|(start, end)| start < end)
            .and_then(|range| binding_identifier(snapshot.bytes(), range));
        let ty = declaration.ty;
        let decidable = !(ty.has_coroutines()
            || ty.has_opaque_types()
            || ty.has_non_region_infer()
            || ty.references_error());
        let mut predicate = LocalTypePredicate {
            declaration_bounded: declaration_range.is_some(),
            decidable,
            copy: false,
            send: Answer::Unknown,
            sync: Answer::Unknown,
            needs_drop: false,
        };
        // The trait system is asked only for rows that will carry answers.
        if decidable && declaration_range.is_some() {
            predicate.copy = tcx.type_is_copy_modulo_regions(typing_env, ty);
            predicate.needs_drop = ty.needs_drop(tcx, typing_env);
            let (infcx, param_env) = tcx.infer_ctxt().build_with_typing_env(typing_env);
            let implements = |marker: Option<DefId>| {
                marker.map_or(Answer::Unknown, |marker| {
                    answer(infcx.type_implements_trait(marker, [ty], param_env))
                })
            };
            predicate.send = implements(send_trait);
            predicate.sync = implements(sync_trait);
        }
        let codes = classify_local_type(predicate);
        let ledger = rows
            .resolution
            .ledgers
            .last_mut()
            .ok_or(DriverError::StructuralEncoding)?;
        *ledger = count_candidate(*ledger, codes.is_some()).ok_or(DriverError::ResourceLimit)?;
        let (Some([copy, send, sync, needs_drop]), Some((declaration_start, declaration_end))) =
            (codes, declaration_range)
        else {
            continue;
        };
        rows.resolution
            .local_types
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        rows.resolution.local_types.push(LocalType {
            body,
            local: local.as_u32(),
            source_id: 0,
            copy,
            send,
            sync,
            needs_drop,
            declaration_start,
            declaration_end,
        });
    }
    Ok(())
}
