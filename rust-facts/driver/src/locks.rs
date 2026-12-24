//! Lock acquisitions: which calls take a standard-library lock, which
//! lock each takes, and which variable holds the guard.
//!
//! The admission rules are pure functions of a few observations so they
//! can be modelled (`formal/rocq/RustFactsLocks.v`, invariants R0 to R4)
//! and tested without a compiler. The scanner below computes the
//! observations from Built MIR.
//!
//! A call is a **candidate** when the compiler resolved it to an inherent
//! method of `std::sync::Mutex` or `std::sync::RwLock`. Nothing is decided
//! from the method's spelling alone: a user method named `lock` is not a
//! candidate, because the compiler did not resolve it to one of those two
//! types. Among the candidates, `Mutex::lock`, `RwLock::read` and
//! `RwLock::write` are emitted; every other one that takes the lock as
//! its receiver (`try_lock`, `get_mut`, `is_poisoned` and so on) is counted
//! as excluded.
//!
//! The lock is named by walking back from the receiver of the call
//! through at most [`TRACE_CAP`] single assignments. The walk ends at a
//! `static`, at a field of a struct, or untraced. The guard is followed
//! forward through at most [`TRACE_CAP`] moves until it reaches a variable
//! written in the source; a guard that reaches none is a temporary.

use super::place_use::{UseRows, count_candidate};
use super::resolution::{definition_hash, definition_range};
use super::structural::{binding_identifier, local_source_range};
use super::{DriverError, SourceSnapshot};
use libcpg_rust_fact_wire::locks::{
    LOCK_EXCLUSIVE, LOCK_SHARED, LockAcquisition, PRIMITIVE_MUTEX, PRIMITIVE_RWLOCK,
    RESOURCE_FIELD, RESOURCE_STATIC, RESOURCE_UNTRACED,
};
use libcpg_rust_fact_wire::resolution::NO_DEFINITION;
use rustc_middle::mir::{self, Operand, ProjectionElem, Rvalue, StatementKind, TerminatorKind};
use rustc_middle::ty::{self, Ty, TyCtxt};
use rustc_span::Symbol;
use rustc_span::def_id::DefId;

/// Most assignments followed back from a receiver, and most moves
/// followed forward from a guard.
pub const TRACE_CAP: usize = 8;
/// Most lock rows emitted for one file.
pub const LOCK_ROW_CAP: usize = 4_096;

/// Which inherent method of a lock type a candidate call reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMethod {
    /// `lock`.
    Lock,
    /// `read`.
    Read,
    /// `write`.
    Write,
    /// Any other method.
    Other,
}

/// The observations the admission rule depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockPredicate {
    /// The call's span is a non-empty range of the admitted source file,
    /// outside any macro expansion.
    pub span_bounded: bool,
    /// The lock type: [`PRIMITIVE_MUTEX`] or [`PRIMITIVE_RWLOCK`].
    pub primitive: u8,
    /// The method the compiler resolved the call to.
    pub method: LockMethod,
}

/// The mode to emit for a candidate call, or `None` to exclude it.
#[must_use]
pub const fn classify_lock(predicate: LockPredicate) -> Option<u8> {
    if !predicate.span_bounded {
        return None;
    }
    match (predicate.primitive, predicate.method) {
        (PRIMITIVE_MUTEX, LockMethod::Lock) | (PRIMITIVE_RWLOCK, LockMethod::Write) => {
            Some(LOCK_EXCLUSIVE)
        }
        (PRIMITIVE_RWLOCK, LockMethod::Read) => Some(LOCK_SHARED),
        _ => None,
    }
}

/// Where the value of a local comes from, for a local assigned exactly
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin<R> {
    /// The value of another local, a reference to it, or what it
    /// dereferences to.
    Alias(u32),
    /// A reference to a `static`.
    Static(R),
    /// A reference to, or the value of, a field of a struct.
    Field(R),
    /// Anything else, including a local that is a parameter or is
    /// assigned more than once.
    Opaque,
}

/// The lock a receiver was traced to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource<R> {
    /// A `static`.
    Static(R),
    /// A field of a struct.
    Field(R),
    /// Neither, within [`TRACE_CAP`] assignments.
    Untraced,
}

/// Follows the origin of `start` through aliases. Looks at no more than
/// [`TRACE_CAP`] locals, so a chain of aliases that is longer, or that
/// returns to a local it left, is untraced.
#[must_use]
pub fn trace_resource<R>(start: u32, origin: impl Fn(u32) -> Origin<R>) -> Resource<R> {
    let mut local = start;
    for _ in 0..TRACE_CAP {
        match origin(local) {
            Origin::Alias(next) => local = next,
            Origin::Static(resource) => return Resource::Static(resource),
            Origin::Field(resource) => return Resource::Field(resource),
            Origin::Opaque => return Resource::Untraced,
        }
    }
    Resource::Untraced
}

/// What becomes of the guard a local holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holder {
    /// The local is a variable written in the source.
    Variable,
    /// The guard is moved into exactly one other local.
    MovedTo(u32),
    /// The guard is not moved on, or is moved into more than one local.
    Temporary,
}

/// The variable that ends up holding the guard first placed in `start`,
/// or `None` when the guard stays a temporary. Looks at no more than
/// [`TRACE_CAP`] locals.
#[must_use]
pub fn trace_guard(start: u32, holder: impl Fn(u32) -> Holder) -> Option<u32> {
    let mut local = start;
    for _ in 0..TRACE_CAP {
        match holder(local) {
            Holder::Variable => return Some(local),
            Holder::MovedTo(next) => local = next,
            Holder::Temporary => return None,
        }
    }
    None
}

/// A definition path hash, and the range of the definition's name when it
/// is written in the admitted source file.
pub type NamedDefinition = ([u8; 16], Option<(u64, u64)>);

/// What the scan found about one emitted acquisition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockObservation {
    /// The body containing the call.
    pub body: u32,
    /// The basic block the call ends.
    pub basic_block: u32,
    /// The lock type.
    pub primitive: u8,
    /// The mode [`classify_lock`] returned.
    pub mode: u8,
    /// The lock the receiver was traced to.
    pub resource: Resource<NamedDefinition>,
    /// The call expression's range.
    pub call: (u64, u64),
    /// The range of the name of the variable holding the guard.
    pub guard: Option<(u64, u64)>,
}

/// The row for an emitted acquisition. A lock whose definition hash would
/// read as "no definition" is reported untraced, and an empty range is
/// reported as no range.
#[must_use]
pub const fn lock_row(observation: LockObservation) -> LockAcquisition {
    let (kind, (hash, range)) = match observation.resource {
        Resource::Static(named) => (RESOURCE_STATIC, named),
        Resource::Field(named) => (RESOURCE_FIELD, named),
        Resource::Untraced => (RESOURCE_UNTRACED, (NO_DEFINITION, None)),
    };
    let mut named = false;
    let mut index = 0;
    while index < hash.len() {
        named |= hash[index] != 0;
        index += 1;
    }
    let (resource_kind, resource, range) = if named {
        (kind, hash, range)
    } else {
        (RESOURCE_UNTRACED, NO_DEFINITION, None)
    };
    let (resource_start, resource_end) = match range {
        Some((start, end)) if start < end => (start, end),
        _ => (0, 0),
    };
    let (guard_start, guard_end) = match observation.guard {
        Some((start, end)) if start < end => (start, end),
        _ => (0, 0),
    };
    LockAcquisition {
        body: observation.body,
        basic_block: observation.basic_block,
        source_id: 0,
        mode: observation.mode,
        primitive: observation.primitive,
        resource_kind,
        resource,
        call_start: observation.call.0,
        call_end: observation.call.1,
        resource_start,
        resource_end,
        guard_start,
        guard_end,
    }
}

/// The standard-library definitions the scanner recognises.
struct Known {
    mutex: Option<DefId>,
    rwlock: Option<DefId>,
    guards: [Option<DefId>; 3],
    deref: [Option<DefId>; 2],
}

impl Known {
    fn new(tcx: TyCtxt<'_>) -> Self {
        let item = |name: &str| tcx.get_diagnostic_item(Symbol::intern(name));
        Self {
            mutex: item("Mutex"),
            rwlock: item("RwLock"),
            guards: [
                item("MutexGuard"),
                item("RwLockReadGuard"),
                item("RwLockWriteGuard"),
            ],
            deref: [
                tcx.lang_items().deref_trait(),
                tcx.lang_items().deref_mut_trait(),
            ],
        }
    }

    /// Whether `ty` is, or has among its first few type arguments, a
    /// guard type.
    fn holds_guard<'tcx>(&self, ty: Ty<'tcx>) -> bool {
        ty.walk().take(16).any(|part| {
            part.as_type().is_some_and(|part| match part.kind() {
                ty::Adt(adt, _) => self.guards.contains(&Some(adt.did())),
                _ => false,
            })
        })
    }
}

/// How often a local is assigned, and from what when it is once.
#[derive(Clone, Copy)]
enum Assigned {
    Never,
    Once(Origin<DefId>),
    Repeatedly,
}

/// Into which locals the value of a local is moved.
#[derive(Clone, Copy)]
enum Moves {
    Nowhere,
    Into(u32),
    Several,
}

/// Per-local tables of one body, built only for a body that has a
/// candidate call.
struct Tables {
    assigned: Vec<Assigned>,
    moves: Vec<Moves>,
}

impl Tables {
    fn assign(&mut self, local: mir::Local, origin: Origin<DefId>) {
        let slot = &mut self.assigned[local.as_usize()];
        *slot = match slot {
            Assigned::Never => Assigned::Once(origin),
            Assigned::Once(_) | Assigned::Repeatedly => Assigned::Repeatedly,
        };
    }

    fn moved(&mut self, from: mir::Local, into: mir::Local) {
        let slot = &mut self.moves[from.as_usize()];
        *slot = match slot {
            Moves::Nowhere => Moves::Into(into.as_u32()),
            Moves::Into(_) | Moves::Several => Moves::Several,
        };
    }
}

/// The origin a place stands for: the field it ends in, or the local it
/// is reached from through dereferences alone.
fn place_origin<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &mir::Body<'tcx>,
    place: mir::Place<'tcx>,
) -> Origin<DefId> {
    let projection = place.projection.as_slice();
    let last_field = projection
        .iter()
        .rposition(|element| matches!(element, ProjectionElem::Field(..)));
    let after = last_field.map_or(0, |index| index + 1);
    if !projection[after..]
        .iter()
        .all(|element| matches!(element, ProjectionElem::Deref))
    {
        return Origin::Opaque;
    }
    let Some(index) = last_field else {
        return Origin::Alias(place.local.as_u32());
    };
    let ProjectionElem::Field(field, _) = projection[index] else {
        return Origin::Opaque;
    };
    let owner = mir::Place::ty_from(place.local, &projection[..index], &mir.local_decls, tcx);
    match owner.ty.kind() {
        ty::Adt(adt, _) if adt.is_struct() => adt
            .non_enum_variant()
            .fields
            .get(field)
            .map_or(Origin::Opaque, |definition| Origin::Field(definition.did)),
        _ => Origin::Opaque,
    }
}

/// The origin an operand stands for.
fn operand_origin<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &mir::Body<'tcx>,
    operand: &Operand<'tcx>,
) -> Origin<DefId> {
    match operand {
        Operand::Copy(place) | Operand::Move(place) => place_origin(tcx, mir, *place),
        Operand::Constant(constant) => constant
            .check_static_ptr(tcx)
            .map_or(Origin::Opaque, Origin::Static),
        _ => Origin::Opaque,
    }
}

/// The definition a call names, when it names one.
fn named_callee<'tcx>(func: &Operand<'tcx>) -> Option<DefId> {
    match func.constant()?.const_.ty().kind() {
        ty::FnDef(definition, _) => Some(*definition),
        _ => None,
    }
}

fn build_tables<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &mir::Body<'tcx>,
    known: &Known,
) -> Result<Tables, DriverError> {
    let locals = mir.local_decls.len();
    let mut tables = Tables {
        assigned: Vec::new(),
        moves: Vec::new(),
    };
    tables
        .assigned
        .try_reserve_exact(locals)
        .map_err(|_| DriverError::ResourceLimit)?;
    tables
        .moves
        .try_reserve_exact(locals)
        .map_err(|_| DriverError::ResourceLimit)?;
    tables.assigned.resize(locals, Assigned::Never);
    tables.moves.resize(locals, Moves::Nowhere);
    for block in mir.basic_blocks.iter() {
        for statement in &block.statements {
            let StatementKind::Assign(assignment) = &statement.kind else {
                continue;
            };
            let (place, value) = &**assignment;
            let Some(target) = place.as_local() else {
                continue;
            };
            let origin = match value {
                Rvalue::Ref(_, _, source) | Rvalue::CopyForDeref(source) => {
                    place_origin(tcx, mir, *source)
                }
                Rvalue::Use(operand, ..) => {
                    if let Operand::Move(source) = operand
                        && known.holds_guard(mir.local_decls[target].ty)
                    {
                        tables.moved(source.local, target);
                    }
                    operand_origin(tcx, mir, operand)
                }
                _ => Origin::Opaque,
            };
            tables.assign(target, origin);
        }
        let Some(terminator) = &block.terminator else {
            continue;
        };
        let TerminatorKind::Call {
            func,
            args,
            destination,
            ..
        } = &terminator.kind
        else {
            continue;
        };
        let Some(target) = destination.as_local() else {
            continue;
        };
        let dereferences = named_callee(func).is_some_and(|callee| {
            let of = tcx.trait_of_assoc(callee);
            of.is_some() && known.deref.contains(&of)
        });
        let origin = match (dereferences, args.first().map(|argument| &argument.node)) {
            (true, Some(Operand::Copy(receiver) | Operand::Move(receiver))) => receiver
                .as_local()
                .map_or(Origin::Opaque, |local| Origin::Alias(local.as_u32())),
            _ => Origin::Opaque,
        };
        tables.assign(target, origin);
        if known.holds_guard(mir.local_decls[target].ty) {
            for argument in args {
                if let Operand::Move(source) = &argument.node
                    && let Some(source) = source.as_local()
                {
                    tables.moved(source, target);
                }
            }
        }
    }
    Ok(tables)
}

/// The lock type and method of a candidate call: an inherent method of
/// `Mutex` or `RwLock` whose receiver is that type.
fn candidate<'tcx>(
    tcx: TyCtxt<'tcx>,
    mir: &mir::Body<'tcx>,
    known: &Known,
    func: &Operand<'tcx>,
    receiver: Option<&Operand<'tcx>>,
) -> Option<(u8, LockMethod)> {
    let callee = named_callee(func)?;
    let ty::Adt(adt, _) = receiver?.ty(&mir.local_decls, tcx).peel_refs().kind() else {
        return None;
    };
    let lock_type = Some(adt.did());
    let primitive = if lock_type == known.mutex {
        PRIMITIVE_MUTEX
    } else if lock_type == known.rwlock {
        PRIMITIVE_RWLOCK
    } else {
        return None;
    };
    // An inherent method of the lock type itself, not a function of
    // another type that happens to take a lock first.
    let owner = tcx.opt_parent(callee)?;
    if !tcx.inherent_impls(adt.did()).contains(&owner) {
        return None;
    }
    let method = match tcx.opt_item_name(callee)?.as_str() {
        "lock" => LockMethod::Lock,
        "read" => LockMethod::Read,
        "write" => LockMethod::Write,
        _ => LockMethod::Other,
    };
    Some((primitive, method))
}

/// Counts every candidate call of `mir` in the current body's lock ledger
/// and appends a row for each emitted one. `count` is called once per
/// candidate and enforces the scan's overall candidate bound.
#[inline(never)]
pub(crate) fn record_locks<'tcx>(
    tcx: TyCtxt<'tcx>,
    snapshot: &SourceSnapshot,
    mir: &mir::Body<'tcx>,
    rows: &mut UseRows,
    body: u32,
    mut count: impl FnMut() -> Result<(), DriverError>,
) -> Result<(), DriverError> {
    let known = Known::new(tcx);
    if known.mutex.is_none() && known.rwlock.is_none() {
        return Ok(());
    }
    let mut tables: Option<Tables> = None;
    for (block_index, block) in mir.basic_blocks.iter_enumerated() {
        let Some(terminator) = &block.terminator else {
            continue;
        };
        let TerminatorKind::Call {
            func,
            args,
            destination,
            ..
        } = &terminator.kind
        else {
            continue;
        };
        let receiver = args.first().map(|argument| &argument.node);
        let Some((primitive, method)) = candidate(tcx, mir, &known, func, receiver) else {
            continue;
        };
        count()?;
        let call = local_source_range(tcx, snapshot, terminator.source_info.span)
            .filter(|(start, end)| start < end);
        let mode = classify_lock(LockPredicate {
            span_bounded: call.is_some(),
            primitive,
            method,
        });
        let ledger = rows
            .locks
            .ledgers
            .last_mut()
            .ok_or(DriverError::StructuralEncoding)?;
        *ledger = count_candidate(*ledger, mode.is_some()).ok_or(DriverError::ResourceLimit)?;
        let (Some(mode), Some(call), Some(receiver)) = (mode, call, receiver) else {
            continue;
        };
        let tables = match &mut tables {
            Some(tables) => tables,
            empty => empty.insert(build_tables(tcx, mir, &known)?),
        };
        let origin_of = |local: u32| match tables.assigned.get(local as usize) {
            Some(Assigned::Once(origin)) => *origin,
            _ => Origin::Opaque,
        };
        let traced = match operand_origin(tcx, mir, receiver) {
            Origin::Alias(local) => trace_resource(local, origin_of),
            Origin::Static(definition) => Resource::Static(definition),
            Origin::Field(definition) => Resource::Field(definition),
            Origin::Opaque => Resource::Untraced,
        };
        let name = |definition: DefId| {
            (
                definition_hash(tcx, definition),
                definition_range(tcx, snapshot, definition),
            )
        };
        let resource = match traced {
            Resource::Static(definition) => Resource::Static(name(definition)),
            Resource::Field(definition) => Resource::Field(name(definition)),
            Resource::Untraced => Resource::Untraced,
        };
        let guard = destination
            .as_local()
            .and_then(|local| {
                trace_guard(local.as_u32(), |local| {
                    let index = mir::Local::from_u32(local);
                    match (
                        mir.local_decls[index].is_user_variable(),
                        tables.moves[local as usize],
                    ) {
                        (true, _) => Holder::Variable,
                        (false, Moves::Into(next)) => Holder::MovedTo(next),
                        (false, Moves::Nowhere | Moves::Several) => Holder::Temporary,
                    }
                })
            })
            .and_then(|variable| {
                let declaration = &mir.local_decls[mir::Local::from_u32(variable)];
                local_source_range(tcx, snapshot, declaration.source_info.span)
                    .filter(|(start, end)| start < end)
                    .and_then(|range| binding_identifier(snapshot.bytes(), range))
            });
        if rows.locks.acquisitions.len() == LOCK_ROW_CAP {
            return Err(DriverError::ResourceLimit);
        }
        rows.locks
            .acquisitions
            .try_reserve(1)
            .map_err(|_| DriverError::ResourceLimit)?;
        rows.locks.acquisitions.push(lock_row(LockObservation {
            body,
            basic_block: block_index.as_u32(),
            primitive,
            mode,
            resource,
            call,
            guard,
        }));
    }
    Ok(())
}
