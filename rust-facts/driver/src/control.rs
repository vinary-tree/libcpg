//! The additive Built-MIR v2 producer. It borrows the same pinned MIR body as
//! the existing first-site scan and emits only the versioned wire relations.
//! No graph, inferred callee, or source-coordinate approximation is built.

use super::{DriverError, SourceSnapshot, structural::local_source_range};
use libcpg_rust_fact_wire::Artifact;
use libcpg_rust_fact_wire::control::{
    Block, ControlArtifact, ControlLedger, ControlLimits, CountPair, Edge, Scope, SpanFrame,
    Statement, Terminator,
};
use rustc_ast::InlineAsmOptions;
use rustc_middle::mir::{
    BasicBlock, Body, InlineAsmMacro, InlineAsmOperand, MirPhase, StatementKind, TerminatorKind,
    UnwindAction, UnwindTerminateReason,
};
use rustc_middle::ty::{self, TyCtxt};
use rustc_span::hygiene::AstPass;
use rustc_span::{DesugaringKind, ExpnKind, MacroKind, Span};

pub(crate) const CONTROL_WIRE_CAP: usize = 4 * 1024 * 1024;

/// The scan-to-candidate closure checked independently of the first-site
/// predicate. The full-compiler and publication gates remain separate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ControlClosure {
    pub bodies: usize,
    pub visited: usize,
    pub body_rows: usize,
    pub ledger_rows: usize,
    pub observed_targets: u64,
    pub emitted_targets: u64,
}

impl ControlClosure {
    pub(crate) fn is_closed(self) -> bool {
        self.visited == self.bodies
            && self.body_rows == self.bodies
            && self.ledger_rows == self.bodies
            && self.observed_targets == self.emitted_targets
    }
}

pub(crate) fn limits() -> ControlLimits {
    let mut result = ControlLimits::qualification();
    result.base.artifact_bytes = CONTROL_WIRE_CAP;
    result
}

fn bounded_push<T>(rows: &mut Vec<T>, value: T, cap: usize) -> Result<(), DriverError> {
    if rows.len() >= cap {
        return Err(DriverError::ResourceLimit);
    }
    rows.try_reserve(1)
        .map_err(|_| DriverError::ResourceLimit)?;
    rows.push(value);
    Ok(())
}

fn as_u32(value: usize) -> Result<u32, DriverError> {
    u32::try_from(value).map_err(|_| DriverError::ResourceLimit)
}

fn as_u64(value: usize) -> Result<u64, DriverError> {
    u64::try_from(value).map_err(|_| DriverError::ResourceLimit)
}

fn pair(visited: usize, emitted: usize) -> Result<CountPair, DriverError> {
    Ok(CountPair {
        visited: as_u64(visited)?,
        emitted: as_u64(emitted)?,
    })
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ControlRows {
    pub scopes: Vec<Scope>,
    pub blocks: Vec<Block>,
    pub statements: Vec<Statement>,
    pub terminators: Vec<Terminator>,
    pub edges: Vec<Edge>,
    pub span_frames: Vec<SpanFrame>,
    pub ledgers: Vec<ControlLedger>,
    pub observed_targets: u64,
    pub emitted_targets: u64,
    estimated_wire_bytes: usize,
    span_label_bytes: usize,
}

impl ControlRows {
    fn charge(&mut self, bytes: usize) -> Result<(), DriverError> {
        self.estimated_wire_bytes = self
            .estimated_wire_bytes
            .checked_add(bytes)
            .ok_or(DriverError::ResourceLimit)?;
        if self.estimated_wire_bytes > CONTROL_WIRE_CAP {
            return Err(DriverError::ResourceLimit);
        }
        Ok(())
    }

    fn push_scope(&mut self, row: Scope, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 16)?;
        bounded_push(&mut self.scopes, row, l.scopes)
    }

    fn push_block(&mut self, row: Block, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 16)?;
        bounded_push(&mut self.blocks, row, l.blocks)
    }

    fn push_statement(&mut self, row: Statement, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 20)?;
        bounded_push(&mut self.statements, row, l.statements)
    }

    fn push_terminator(&mut self, row: Terminator, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 44)?;
        bounded_push(&mut self.terminators, row, l.terminators)
    }

    fn push_edge(&mut self, row: Edge, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 36)?;
        bounded_push(&mut self.edges, row, l.edges)
    }

    fn push_span(&mut self, row: SpanFrame, l: &ControlLimits) -> Result<(), DriverError> {
        if row.label.len() > l.span_label_bytes {
            return Err(DriverError::ResourceLimit);
        }
        self.span_label_bytes = self
            .span_label_bytes
            .checked_add(row.label.len())
            .ok_or(DriverError::ResourceLimit)?;
        if self.span_label_bytes > l.total_span_label_bytes {
            return Err(DriverError::ResourceLimit);
        }
        self.charge(8 + 40 + row.label.len())?;
        bounded_push(&mut self.span_frames, row, l.span_frames)
    }

    fn push_ledger(&mut self, row: ControlLedger, l: &ControlLimits) -> Result<(), DriverError> {
        self.charge(8 + 104)?;
        bounded_push(&mut self.ledgers, row, l.base.bodies)
    }

    pub(crate) fn into_artifact(self, base: Artifact) -> ControlArtifact {
        ControlArtifact {
            base,
            scopes: self.scopes,
            blocks: self.blocks,
            statements: self.statements,
            terminators: self.terminators,
            edges: self.edges,
            span_frames: self.span_frames,
            control_ledgers: self.ledgers,
        }
    }

    pub(crate) fn scan_body<'tcx>(
        &mut self,
        tcx: TyCtxt<'tcx>,
        snapshot: &SourceSnapshot,
        body: u32,
        mir: &Body<'tcx>,
    ) -> Result<(), DriverError> {
        if mir.phase != MirPhase::Built
            || mir.source_scopes.is_empty()
            || mir.basic_blocks.is_empty()
        {
            return Err(DriverError::UnsupportedMode);
        }
        let l = limits();
        let before = [
            self.scopes.len(),
            self.blocks.len(),
            self.statements.len(),
            self.terminators.len(),
            self.edges.len(),
            self.span_frames.len(),
        ];
        let mut visited_spans = 0_usize;
        for (scope_id, scope) in mir.source_scopes.iter_enumerated() {
            let index = scope_id.as_u32();
            self.push_scope(
                Scope {
                    body,
                    scope: index,
                    parent_scope: scope.parent_scope.map(|p| p.as_u32()),
                    inlined: scope.inlined.is_some(),
                },
                &l,
            )?;
            visited_spans = visited_spans
                .checked_add(
                    self.append_span_chain(tcx, snapshot, body, 1, index, 0, scope.span, &l)?,
                )
                .ok_or(DriverError::ResourceLimit)?;
            if let Some((_, callsite)) = scope.inlined {
                visited_spans = visited_spans
                    .checked_add(
                        self.append_span_chain(tcx, snapshot, body, 2, index, 0, callsite, &l)?,
                    )
                    .ok_or(DriverError::ResourceLimit)?;
            }
        }
        let mut visited_statements = 0_usize;
        let mut visited_edges = 0_usize;
        for (block_id, block) in mir.basic_blocks.iter_enumerated() {
            let block_index = block_id.as_u32();
            self.push_block(
                Block {
                    body,
                    block: block_index,
                    statement_count: as_u32(block.statements.len())?,
                    is_cleanup: block.is_cleanup,
                },
                &l,
            )?;
            for (index, statement) in block.statements.iter().enumerate() {
                visited_statements = visited_statements
                    .checked_add(1)
                    .ok_or(DriverError::ResourceLimit)?;
                self.push_statement(
                    Statement {
                        body,
                        block: block_index,
                        index: as_u32(index)?,
                        kind: statement_kind(&statement.kind),
                        source_scope: statement.source_info.scope.as_u32(),
                    },
                    &l,
                )?;
                visited_spans = visited_spans
                    .checked_add(self.append_span_chain(
                        tcx,
                        snapshot,
                        body,
                        3,
                        block_index,
                        as_u32(index)?,
                        statement.source_info.span,
                        &l,
                    )?)
                    .ok_or(DriverError::ResourceLimit)?;
            }
            let term = block
                .terminator
                .as_ref()
                .ok_or(DriverError::StructuralEncoding)?;
            let start = self.edges.len();
            let row = self.emit_terminator(
                tcx,
                mir,
                body,
                block_id,
                &term.kind,
                term.source_info.scope.as_u32(),
                &l,
            )?;
            self.push_terminator(row, &l)?;
            let observed = term.successors().count();
            visited_edges = visited_edges
                .checked_add(observed)
                .ok_or(DriverError::ResourceLimit)?;
            self.check_successors(term.successors().map(|target| target.as_u32()), start)?;
            visited_spans = visited_spans
                .checked_add(self.append_span_chain(
                    tcx,
                    snapshot,
                    body,
                    4,
                    block_index,
                    0,
                    term.source_info.span,
                    &l,
                )?)
                .ok_or(DriverError::ResourceLimit)?;
        }
        let after = [
            self.scopes.len(),
            self.blocks.len(),
            self.statements.len(),
            self.terminators.len(),
            self.edges.len(),
            self.span_frames.len(),
        ];
        let emitted = core::array::from_fn::<_, 6, _>(|i| after[i] - before[i]);
        self.push_ledger(
            ControlLedger {
                body,
                scopes: pair(mir.source_scopes.len(), emitted[0])?,
                blocks: pair(mir.basic_blocks.len(), emitted[1])?,
                statements: pair(visited_statements, emitted[2])?,
                terminators: pair(mir.basic_blocks.len(), emitted[3])?,
                edges: pair(visited_edges, emitted[4])?,
                span_frames: pair(visited_spans, emitted[5])?,
            },
            &l,
        )?;
        Ok(())
    }

    fn check_successors(
        &self,
        expected: impl Iterator<Item = u32>,
        start: usize,
    ) -> Result<(), DriverError> {
        let mut expected_rows = Vec::new();
        for target in expected {
            bounded_push(&mut expected_rows, target, limits().edges)?;
        }
        let mut actual = Vec::new();
        actual
            .try_reserve_exact(self.edges.len() - start)
            .map_err(|_| DriverError::ResourceLimit)?;
        actual.extend(self.edges[start..].iter().map(|edge| edge.target_block));
        expected_rows.sort_unstable();
        actual.sort_unstable();
        if expected_rows != actual {
            return Err(DriverError::StructuralEncoding);
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the explicit owner coordinate and bounded span inputs mirror the versioned wire fields"
    )]
    fn append_span_chain(
        &mut self,
        tcx: TyCtxt<'_>,
        snapshot: &SourceSnapshot,
        body: u32,
        owner_kind: u8,
        primary: u32,
        secondary: u32,
        span: Span,
        limits: &ControlLimits,
    ) -> Result<usize, DriverError> {
        let mut seen = Vec::new();
        seen.try_reserve_exact(limits.span_depth)
            .map_err(|_| DriverError::ResourceLimit)?;
        let mut current = span;
        loop {
            if seen.len() >= limits.span_depth || seen.contains(&current) {
                return Err(DriverError::ResourceLimit);
            }
            seen.push(current);
            let root = current.ctxt().is_root();
            let exact = if root && !current.is_dummy() {
                local_source_range(tcx, snapshot, current)
            } else {
                None
            };
            let (span_state, source_id, start, end) = if let Some((start, end)) = exact {
                (1, Some(0), start, end)
            } else if root {
                (if current.is_dummy() { 2 } else { 3 }, None, 0, 0)
            } else {
                (if current.is_dummy() { 5 } else { 4 }, None, 0, 0)
            };
            let (expansion_kind, label) = if root {
                (0, String::new())
            } else {
                classify_expansion(current)?
            };
            self.push_span(
                SpanFrame {
                    body,
                    owner_kind,
                    span_state,
                    depth: u16::try_from(seen.len() - 1).map_err(|_| DriverError::ResourceLimit)?,
                    primary,
                    secondary,
                    source_id,
                    start,
                    end,
                    expansion_kind,
                    label,
                },
                limits,
            )?;
            if root {
                break;
            }
            current = current
                .parent_callsite()
                .ok_or(DriverError::StructuralEncoding)?;
        }
        Ok(seen.len())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "explicit source, target, role, and cap inputs make each pinned MIR edge check auditable"
    )]
    fn edge(
        &mut self,
        body: u32,
        from: u32,
        target: BasicBlock,
        role: u16,
        switch_value: [u8; 16],
        start: usize,
        block_count: usize,
        l: &ControlLimits,
    ) -> Result<(), DriverError> {
        if target.index() >= block_count {
            return Err(DriverError::StructuralEncoding);
        }
        self.push_edge(
            Edge {
                body,
                from_block: from,
                ordinal: as_u32(self.edges.len() - start)?,
                target_block: target.as_u32(),
                role,
                operational: !matches!(role, 14 | 15),
                switch_value,
            },
            l,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each pinned MIR terminator is emitted with its explicit owner, scope, and admission limits"
    )]
    fn emit_terminator<'tcx>(
        &mut self,
        tcx: TyCtxt<'tcx>,
        mir: &Body<'tcx>,
        body: u32,
        block: BasicBlock,
        kind: &TerminatorKind<'tcx>,
        scope: u32,
        l: &ControlLimits,
    ) -> Result<Terminator, DriverError> {
        let from = block.as_u32();
        let start = self.edges.len();
        let count = mir.basic_blocks.len();
        let zero = [0; 16];
        let mut t = Terminator {
            body,
            block: from,
            kind: 0,
            term_flags: 0,
            source_scope: scope,
            call_class: 0,
            unwind_action: 0,
            assert_expected: 2,
            switch_type: 0,
            switch_bits: 0,
            declared_fn_def_hash: zero,
            observed_target_count: 0,
        };
        match kind {
            TerminatorKind::Goto { target } => {
                t.kind = 1;
                t.observed_target_count = 1;
                self.edge(body, from, *target, 1, zero, start, count, l)?;
            }
            TerminatorKind::SwitchInt { discr, targets } => {
                t.kind = 2;
                (t.switch_type, t.switch_bits) = switch_type(discr.ty(&mir.local_decls, tcx))?;
                t.observed_target_count = as_u32(targets.all_targets().len())?;
                let mut cases = Vec::new();
                cases
                    .try_reserve_exact(targets.iter().len())
                    .map_err(|_| DriverError::ResourceLimit)?;
                cases.extend(targets.iter());
                cases.sort_unstable_by_key(|(value, _)| *value);
                for (value, target) in cases {
                    self.edge(body, from, target, 2, value.to_le_bytes(), start, count, l)?;
                }
                self.edge(body, from, targets.otherwise(), 3, zero, start, count, l)?;
            }
            TerminatorKind::UnwindResume => t.kind = 3,
            TerminatorKind::UnwindTerminate(reason) => {
                t.kind = 4;
                t.unwind_action = terminate_reason(*reason);
            }
            TerminatorKind::Return => t.kind = 5,
            TerminatorKind::Unreachable => t.kind = 6,
            TerminatorKind::Drop {
                target,
                unwind,
                replace,
                drop,
                ..
            } => {
                t.kind = 7;
                t.term_flags = if *replace { 16 } else { 0 };
                t.unwind_action = unwind_code(*unwind);
                t.observed_target_count = 1 + u32::from(drop.is_some());
                self.edge(body, from, *target, 4, zero, start, count, l)?;
                if let UnwindAction::Cleanup(cleanup) = unwind {
                    self.edge(body, from, *cleanup, 5, zero, start, count, l)?;
                }
                if let Some(drop) = drop {
                    self.edge(body, from, *drop, 6, zero, start, count, l)?;
                }
            }
            TerminatorKind::Call {
                func,
                target,
                unwind,
                ..
            } => {
                t.kind = 8;
                (t.call_class, t.declared_fn_def_hash) = call_class(tcx, func, mir)?;
                t.unwind_action = unwind_code(*unwind);
                t.observed_target_count = u32::from(target.is_some());
                if let Some(target) = target {
                    self.edge(body, from, *target, 7, zero, start, count, l)?;
                }
                if let UnwindAction::Cleanup(cleanup) = unwind {
                    self.edge(body, from, *cleanup, 8, zero, start, count, l)?;
                }
            }
            TerminatorKind::TailCall { func, .. } => {
                t.kind = 9;
                (t.call_class, t.declared_fn_def_hash) = call_class(tcx, func, mir)?;
            }
            TerminatorKind::Assert {
                expected,
                target,
                unwind,
                ..
            } => {
                t.kind = 10;
                t.assert_expected = u8::from(*expected);
                t.unwind_action = unwind_code(*unwind);
                t.observed_target_count = 1;
                self.edge(body, from, *target, 9, zero, start, count, l)?;
                if let UnwindAction::Cleanup(cleanup) = unwind {
                    self.edge(body, from, *cleanup, 10, zero, start, count, l)?;
                }
            }
            TerminatorKind::Yield { resume, drop, .. } => {
                t.kind = 11;
                t.observed_target_count = 1 + u32::from(drop.is_some());
                self.edge(body, from, *resume, 11, zero, start, count, l)?;
                if let Some(drop) = drop {
                    self.edge(body, from, *drop, 12, zero, start, count, l)?;
                }
            }
            TerminatorKind::CoroutineDrop => t.kind = 12,
            TerminatorKind::FalseEdge {
                real_target,
                imaginary_target,
            } => {
                t.kind = 13;
                t.observed_target_count = 2;
                self.edge(body, from, *real_target, 13, zero, start, count, l)?;
                self.edge(body, from, *imaginary_target, 14, zero, start, count, l)?;
            }
            TerminatorKind::FalseUnwind {
                real_target,
                unwind,
            } => {
                t.kind = 14;
                t.unwind_action = unwind_code(*unwind);
                t.observed_target_count = 1;
                self.edge(body, from, *real_target, 13, zero, start, count, l)?;
                if let UnwindAction::Cleanup(cleanup) = unwind {
                    self.edge(body, from, *cleanup, 15, zero, start, count, l)?;
                }
            }
            TerminatorKind::InlineAsm {
                asm_macro,
                operands,
                options,
                targets,
                unwind,
                ..
            } => {
                t.kind = 15;
                let naked = *asm_macro == InlineAsmMacro::NakedAsm;
                let noreturn = options.contains(InlineAsmOptions::NORETURN);
                let may_unwind = options.contains(InlineAsmOptions::MAY_UNWIND);
                let fallthrough = !naked && !noreturn;
                t.term_flags = u16::from(fallthrough)
                    | (u16::from(naked) << 1)
                    | (u16::from(noreturn) << 2)
                    | (u16::from(may_unwind) << 3);
                t.unwind_action = unwind_code(*unwind);
                t.observed_target_count = as_u32(targets.len())?;
                let first_label = usize::from(fallthrough);
                if targets.len() < first_label {
                    return Err(DriverError::StructuralEncoding);
                }
                let mut labels = Vec::new();
                labels
                    .try_reserve_exact(targets.len())
                    .map_err(|_| DriverError::ResourceLimit)?;
                labels.resize(targets.len(), false);
                for operand in operands.iter() {
                    if let InlineAsmOperand::Label { target_index } = operand {
                        if *target_index < first_label
                            || *target_index >= targets.len()
                            || labels[*target_index]
                        {
                            return Err(DriverError::StructuralEncoding);
                        }
                        labels[*target_index] = true;
                    }
                }
                if labels[first_label..].iter().any(|present| !present) {
                    return Err(DriverError::StructuralEncoding);
                }
                for (index, target) in targets.iter().enumerate() {
                    self.edge(
                        body,
                        from,
                        *target,
                        if index == 0 && fallthrough { 18 } else { 16 },
                        zero,
                        start,
                        count,
                        l,
                    )?;
                }
                if let UnwindAction::Cleanup(cleanup) = unwind {
                    self.edge(body, from, *cleanup, 17, zero, start, count, l)?;
                }
            }
        }
        self.observed_targets = self
            .observed_targets
            .checked_add(u64::from(t.observed_target_count))
            .ok_or(DriverError::ResourceLimit)?;
        self.emitted_targets = self
            .emitted_targets
            .checked_add(as_u64(
                self.edges[start..]
                    .iter()
                    .filter(|e| !matches!(e.role, 5 | 8 | 10 | 15 | 17))
                    .count(),
            )?)
            .ok_or(DriverError::ResourceLimit)?;
        if self.observed_targets != self.emitted_targets {
            return Err(DriverError::StructuralEncoding);
        }
        Ok(t)
    }
}

fn statement_kind(kind: &StatementKind<'_>) -> u16 {
    match kind {
        StatementKind::Assign(_) => 1,
        StatementKind::FakeRead(_) => 2,
        StatementKind::SetDiscriminant { .. } => 3,
        StatementKind::StorageLive(_) => 4,
        StatementKind::StorageDead(_) => 5,
        StatementKind::PlaceMention(_) => 6,
        StatementKind::AscribeUserType(..) => 7,
        StatementKind::Coverage(_) => 8,
        StatementKind::Intrinsic(_) => 9,
        StatementKind::ConstEvalCounter => 10,
        StatementKind::Nop => 11,
        StatementKind::BackwardIncompatibleDropHint { .. } => 12,
    }
}

fn terminate_reason(reason: UnwindTerminateReason) -> u8 {
    match reason {
        UnwindTerminateReason::Abi => 3,
        UnwindTerminateReason::InCleanup => 4,
    }
}

fn unwind_code(action: UnwindAction) -> u8 {
    match action {
        UnwindAction::Continue => 1,
        UnwindAction::Unreachable => 2,
        UnwindAction::Terminate(reason) => terminate_reason(reason),
        UnwindAction::Cleanup(_) => 5,
    }
}

fn call_class<'tcx>(
    tcx: TyCtxt<'tcx>,
    func: &rustc_middle::mir::Operand<'tcx>,
    mir: &Body<'tcx>,
) -> Result<(u8, [u8; 16]), DriverError> {
    let mut hash = [0; 16];
    if let Some(constant) = func.constant()
        && let ty::FnDef(def_id, _) = constant.const_.ty().kind()
    {
        let path = tcx.def_path_hash(*def_id);
        hash[..8].copy_from_slice(&path.stable_crate_id().as_u64().to_le_bytes());
        hash[8..].copy_from_slice(&path.local_hash().as_u64().to_le_bytes());
        return Ok((1, hash));
    }
    if matches!(func.ty(&mir.local_decls, tcx).kind(), ty::FnPtr(..)) {
        Ok((2, hash))
    } else {
        Ok((3, hash))
    }
}

fn switch_type(ty: ty::Ty<'_>) -> Result<(u8, u8), DriverError> {
    let width = match ty.kind() {
        ty::Bool => return Ok((1, 1)),
        ty::Char => return Ok((2, 32)),
        ty::Int(int) => (3, int_width(*int)),
        ty::Uint(uint) => (4, uint_width(*uint)),
        _ => return Err(DriverError::UnsupportedMode),
    };
    Ok(width)
}

fn int_width(ty: ty::IntTy) -> u8 {
    match ty {
        ty::IntTy::I8 => 8,
        ty::IntTy::I16 => 16,
        ty::IntTy::I32 => 32,
        ty::IntTy::I64 | ty::IntTy::Isize => 64,
        ty::IntTy::I128 => 128,
    }
}

fn uint_width(ty: ty::UintTy) -> u8 {
    match ty {
        ty::UintTy::U8 => 8,
        ty::UintTy::U16 => 16,
        ty::UintTy::U32 => 32,
        ty::UintTy::U64 | ty::UintTy::Usize => 64,
        ty::UintTy::U128 => 128,
    }
}

fn classify_expansion(span: Span) -> Result<(u16, String), DriverError> {
    match span.ctxt().outer_expn_data().kind {
        ExpnKind::Root => Err(DriverError::StructuralEncoding),
        ExpnKind::Macro(kind, name) => {
            let id = match kind {
                MacroKind::Bang => 1,
                MacroKind::Attr => 2,
                MacroKind::Derive => 3,
            };
            let text = name.as_str();
            if text.len() > limits().span_label_bytes || text.as_bytes().contains(&0) {
                return Err(DriverError::ResourceLimit);
            }
            Ok((id, text.to_owned()))
        }
        ExpnKind::AstPass(kind) => Ok((
            match kind {
                AstPass::StdImports => 4,
                AstPass::TestHarness => 5,
                AstPass::ProcMacroHarness => 6,
            },
            String::new(),
        )),
        ExpnKind::Desugaring(kind) => Ok((
            match kind {
                DesugaringKind::QuestionMark => 7,
                DesugaringKind::TryBlock => 8,
                DesugaringKind::YeetExpr => 9,
                DesugaringKind::OpaqueTy => 10,
                DesugaringKind::Async => 11,
                DesugaringKind::Await => 12,
                DesugaringKind::ForLoop => 13,
                DesugaringKind::WhileLoop => 14,
                DesugaringKind::BoundModifier => 15,
                DesugaringKind::Contract => 16,
                DesugaringKind::PatTyRange => 17,
                DesugaringKind::FormatLiteral { source: true } => 18,
                DesugaringKind::FormatLiteral { source: false } => 19,
                DesugaringKind::RangeExpr => 20,
            },
            String::new(),
        )),
    }
}

#[cfg(test)]
mod formal_properties {
    use super::{ControlClosure, ControlRows};
    use libcpg_rust_fact_wire::control::Edge;
    use proptest::prelude::*;
    use std::thread;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]
        #[test]
        fn prop_d1_complete_needs_exact_owner_roster(
            bodies in 0_usize..4096,
            visited in 0_usize..4097,
            body_rows in 0_usize..4097,
        ) {
            let closure = ControlClosure {
                bodies, visited, body_rows, ledger_rows: bodies,
                observed_targets: 0, emitted_targets: 0,
            };
            prop_assert_eq!(closure.is_closed(), visited == bodies && body_rows == bodies);
        }

        #[test]
        fn prop_d4_dropped_target_forbids_candidate(
            bodies in 0_usize..4096,
            observed in 0_u64..262144,
            missing in 1_u64..1024,
        ) {
            let closure = ControlClosure {
                bodies, visited: bodies, body_rows: bodies, ledger_rows: bodies,
                observed_targets: observed + missing,
                emitted_targets: observed,
            };
            prop_assert!(!closure.is_closed());
        }

        #[test]
        fn prop_d5_dropped_ledger_forbids_candidate(bodies in 1_usize..4096) {
            let closure = ControlClosure {
                bodies, visited: bodies, body_rows: bodies,
                ledger_rows: bodies - 1,
                observed_targets: 0, emitted_targets: 0,
            };
            prop_assert!(!closure.is_closed());
        }

        #[test]
        fn d1_d4_d5_closed_scan_requires_exact_body_ledger_and_target_coverage(
            bodies in 0_usize..4096,
            visited in 0_usize..4097,
            body_rows in 0_usize..4097,
            ledger_rows in 0_usize..4097,
            observed_targets in 0_u64..262145,
            emitted_targets in 0_u64..262145,
        ) {
            let closure = ControlClosure {
                bodies,
                visited,
                body_rows,
                ledger_rows,
                observed_targets,
                emitted_targets,
            };
            prop_assert_eq!(closure.is_closed(),
                visited == bodies && body_rows == bodies && ledger_rows == bodies
                    && observed_targets == emitted_targets);
            if visited != bodies || body_rows != bodies || ledger_rows != bodies
                || observed_targets != emitted_targets {
                prop_assert!(!closure.is_closed());
            }
        }
    }

    #[test]
    fn d1_d4_d5_single_missing_observation_is_never_closed() {
        let closed = ControlClosure {
            bodies: 2,
            visited: 2,
            body_rows: 2,
            ledger_rows: 2,
            observed_targets: 3,
            emitted_targets: 3,
        };
        assert!(closed.is_closed());
        for broken in [
            ControlClosure {
                visited: 1,
                ..closed
            },
            ControlClosure {
                body_rows: 1,
                ..closed
            },
            ControlClosure {
                ledger_rows: 1,
                ..closed
            },
            ControlClosure {
                emitted_targets: 2,
                ..closed
            },
        ] {
            assert!(!broken.is_closed());
        }
    }

    #[test]
    fn bounded_successor_multiset_and_owned_rows_run_on_64k_stack() {
        let worker = thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| {
                let count = 32_768_u32;
                let mut rows = ControlRows::default();
                rows.edges.try_reserve_exact(count as usize).unwrap();
                for target in (0..count).rev() {
                    rows.edges.push(Edge {
                        body: 0,
                        from_block: 0,
                        ordinal: count - 1 - target,
                        target_block: target,
                        role: 2,
                        operational: true,
                        switch_value: [0; 16],
                    });
                }
                assert!(rows.check_successors(0..count, 0).is_ok());
                assert!(rows.check_successors(1..count, 0).is_err());
            })
            .unwrap();
        worker
            .join()
            .expect("flat successor reconciliation must not overflow a 64 KiB stack");
    }
}
