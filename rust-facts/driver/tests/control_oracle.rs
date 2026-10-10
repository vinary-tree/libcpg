//! Independent pinned-rustc observation oracle for the v2 producer.
//! This callback never calls the driver's scanner or the v2 encoder. It
//! compares compiler-owned roster, scopes, blocks, successors and call forms
//! with separately compiled and decoded producer output.
#![feature(rustc_private)]

extern crate rustc_ast;
extern crate rustc_driver;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;

use libcpg_rust_fact_driver::{
    BuildSpec, PanicProfile, PinnedCompiler, SourceSnapshot, StructuralOutcome, prepare_control,
};
use libcpg_rust_fact_wire::{TrustedSource, control};
use rustc_ast::InlineAsmOptions;
use rustc_driver::{Callbacks, Compilation, catch_with_exit_code, run_compiler};
use rustc_interface::interface::Compiler;
use rustc_middle::mir::{
    InlineAsmMacro, MirPhase, StatementKind, TerminatorKind, UnwindAction, UnwindTerminateReason,
};
use rustc_middle::ty::{self, TyCtxt};
use rustc_span::hygiene::AstPass;
use rustc_span::{DesugaringKind, ExpnKind, FileName, MacroKind, Span};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug)]
struct OracleScope {
    parent: Option<u32>,
    root: bool,
    dummy: bool,
    inlined: bool,
    span: Vec<OracleSpanFrame>,
    inlined_callsite: Option<Vec<OracleSpanFrame>>,
}

#[derive(Debug, PartialEq, Eq)]
struct OracleSpanFrame {
    state: u8,
    source_id: Option<u32>,
    start: u64,
    end: u64,
    expansion_kind: u16,
    label: String,
}

#[derive(Debug)]
struct OracleStatement {
    kind: u16,
    source_scope: u32,
    span: Vec<OracleSpanFrame>,
}

#[derive(Debug)]
struct OracleBlock {
    statements: Vec<OracleStatement>,
    cleanup: bool,
    successors: Vec<u32>,
    edges: Vec<OracleEdge>,
    terminator_kind: u16,
    terminator_scope: u32,
    terminator_span: Vec<OracleSpanFrame>,
    call_class: Option<u8>,
    unwind_action: u8,
}

#[derive(Debug, PartialEq, Eq)]
struct OracleEdge {
    target: u32,
    role: u16,
    operational: bool,
    switch_value: [u8; 16],
}

#[derive(Debug)]
struct OracleBody {
    key: [u8; 16],
    scopes: Vec<OracleScope>,
    blocks: Vec<OracleBlock>,
}

struct OracleCallbacks {
    bodies: Vec<OracleBody>,
    source: PathBuf,
}

fn observed_statement_kind(kind: &StatementKind<'_>) -> u16 {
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

fn observed_terminator_kind(kind: &TerminatorKind<'_>) -> u16 {
    match kind {
        TerminatorKind::Goto { .. } => 1,
        TerminatorKind::SwitchInt { .. } => 2,
        TerminatorKind::UnwindResume => 3,
        TerminatorKind::UnwindTerminate(_) => 4,
        TerminatorKind::Return => 5,
        TerminatorKind::Unreachable => 6,
        TerminatorKind::Drop { .. } => 7,
        TerminatorKind::Call { .. } => 8,
        TerminatorKind::TailCall { .. } => 9,
        TerminatorKind::Assert { .. } => 10,
        TerminatorKind::Yield { .. } => 11,
        TerminatorKind::CoroutineDrop => 12,
        TerminatorKind::FalseEdge { .. } => 13,
        TerminatorKind::FalseUnwind { .. } => 14,
        TerminatorKind::InlineAsm { .. } => 15,
    }
}

fn observed_edges(kind: &TerminatorKind<'_>) -> Vec<OracleEdge> {
    let mut edges = Vec::new();
    let mut add = |target: u32, role: u16, switch_value: [u8; 16]| {
        edges.push(OracleEdge {
            target,
            role,
            operational: !matches!(role, 14 | 15),
            switch_value,
        });
    };
    let zero = [0; 16];
    match kind {
        TerminatorKind::Goto { target } => add(target.as_u32(), 1, zero),
        TerminatorKind::SwitchInt { targets, .. } => {
            let mut cases: Vec<_> = targets.iter().collect();
            cases.sort_unstable_by_key(|(value, _)| *value);
            for (value, target) in cases {
                add(target.as_u32(), 2, value.to_le_bytes());
            }
            add(targets.otherwise().as_u32(), 3, zero);
        }
        TerminatorKind::Drop {
            target,
            unwind,
            drop,
            ..
        } => {
            add(target.as_u32(), 4, zero);
            if let UnwindAction::Cleanup(cleanup) = unwind {
                add(cleanup.as_u32(), 5, zero);
            }
            if let Some(drop) = drop {
                add(drop.as_u32(), 6, zero);
            }
        }
        TerminatorKind::Call { target, unwind, .. } => {
            if let Some(target) = target {
                add(target.as_u32(), 7, zero);
            }
            if let UnwindAction::Cleanup(cleanup) = unwind {
                add(cleanup.as_u32(), 8, zero);
            }
        }
        TerminatorKind::Assert { target, unwind, .. } => {
            add(target.as_u32(), 9, zero);
            if let UnwindAction::Cleanup(cleanup) = unwind {
                add(cleanup.as_u32(), 10, zero);
            }
        }
        TerminatorKind::Yield { resume, drop, .. } => {
            add(resume.as_u32(), 11, zero);
            if let Some(drop) = drop {
                add(drop.as_u32(), 12, zero);
            }
        }
        TerminatorKind::FalseEdge {
            real_target,
            imaginary_target,
        } => {
            add(real_target.as_u32(), 13, zero);
            add(imaginary_target.as_u32(), 14, zero);
        }
        TerminatorKind::FalseUnwind {
            real_target,
            unwind,
        } => {
            add(real_target.as_u32(), 13, zero);
            if let UnwindAction::Cleanup(cleanup) = unwind {
                add(cleanup.as_u32(), 15, zero);
            }
        }
        TerminatorKind::InlineAsm {
            asm_macro,
            options,
            targets,
            unwind,
            ..
        } => {
            let fallthrough = *asm_macro != InlineAsmMacro::NakedAsm
                && !options.contains(InlineAsmOptions::NORETURN);
            for (index, target) in targets.iter().enumerate() {
                add(
                    target.as_u32(),
                    if index == 0 && fallthrough { 18 } else { 16 },
                    zero,
                );
            }
            if let UnwindAction::Cleanup(cleanup) = unwind {
                add(cleanup.as_u32(), 17, zero);
            }
        }
        TerminatorKind::UnwindResume
        | TerminatorKind::UnwindTerminate(_)
        | TerminatorKind::Return
        | TerminatorKind::Unreachable
        | TerminatorKind::TailCall { .. }
        | TerminatorKind::CoroutineDrop => {}
    }
    edges
}

fn observed_expansion(span: Span) -> (u16, String) {
    match span.ctxt().outer_expn_data().kind {
        ExpnKind::Root => panic!("nonroot span must have an expansion"),
        ExpnKind::Macro(kind, name) => (
            match kind {
                MacroKind::Bang => 1,
                MacroKind::Attr => 2,
                MacroKind::Derive => 3,
            },
            name.as_str().to_owned(),
        ),
        ExpnKind::AstPass(kind) => (
            match kind {
                AstPass::StdImports => 4,
                AstPass::TestHarness => 5,
                AstPass::ProcMacroHarness => 6,
            },
            String::new(),
        ),
        ExpnKind::Desugaring(kind) => (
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
        ),
    }
}

fn observed_span_chain(tcx: TyCtxt<'_>, source: &Path, span: Span) -> Vec<OracleSpanFrame> {
    let mut frames = Vec::new();
    let mut seen = Vec::new();
    let mut current = span;
    loop {
        assert!(
            seen.len() < control::ControlLimits::qualification().span_depth,
            "independent oracle has a bounded ancestry walk"
        );
        assert!(!seen.contains(&current), "cyclic expansion ancestry");
        seen.push(current);
        let root = current.ctxt().is_root();
        let local_range = if root && !current.is_dummy() {
            let file = tcx.sess.source_map().lookup_source_file(current.lo());
            if matches!(&file.name, FileName::Real(name) if name.local_path() == Some(source)) {
                let start = current.lo().0.checked_sub(file.start_pos.0).map(u64::from);
                let end = current.hi().0.checked_sub(file.start_pos.0).map(u64::from);
                start.zip(end).filter(|(lo, hi)| lo <= hi)
            } else {
                None
            }
        } else {
            None
        };
        let (state, source_id, start, end) = match local_range {
            Some((start, end)) => (1, Some(0), start, end),
            None if root && current.is_dummy() => (2, None, 0, 0),
            None if root => (3, None, 0, 0),
            None if current.is_dummy() => (5, None, 0, 0),
            None => (4, None, 0, 0),
        };
        let (expansion_kind, label) = if root {
            (0, String::new())
        } else {
            observed_expansion(current)
        };
        frames.push(OracleSpanFrame {
            state,
            source_id,
            start,
            end,
            expansion_kind,
            label,
        });
        if root {
            break;
        }
        current = current
            .parent_callsite()
            .expect("nonroot expansion ancestry");
    }
    frames
}

fn terminate_reason(reason: UnwindTerminateReason) -> u8 {
    match reason {
        UnwindTerminateReason::Abi => 3,
        UnwindTerminateReason::InCleanup => 4,
    }
}

fn unwind_action(action: UnwindAction) -> u8 {
    match action {
        UnwindAction::Continue => 1,
        UnwindAction::Unreachable => 2,
        UnwindAction::Terminate(reason) => terminate_reason(reason),
        UnwindAction::Cleanup(_) => 5,
    }
}

impl Callbacks for OracleCallbacks {
    fn after_expansion<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        for owner in tcx.hir_body_owners() {
            assert!(tcx.is_mir_available(owner.to_def_id()));
            let hash = tcx.def_path_hash(owner.to_def_id());
            let mut key = [0; 16];
            key[..8].copy_from_slice(&hash.stable_crate_id().as_u64().to_le_bytes());
            key[8..].copy_from_slice(&hash.local_hash().as_u64().to_le_bytes());
            let mir = tcx.mir_built(owner).borrow();
            assert_eq!(mir.phase, MirPhase::Built);
            let scopes = mir
                .source_scopes
                .iter()
                .map(|scope| OracleScope {
                    parent: scope.parent_scope.map(|parent| parent.as_u32()),
                    root: scope.span.ctxt().is_root(),
                    dummy: scope.span.is_dummy(),
                    inlined: scope.inlined.is_some(),
                    span: observed_span_chain(tcx, &self.source, scope.span),
                    inlined_callsite: scope
                        .inlined
                        .map(|(_, callsite)| observed_span_chain(tcx, &self.source, callsite)),
                })
                .collect();
            let blocks = mir
                .basic_blocks
                .iter()
                .map(|block| {
                    let term = block
                        .terminator
                        .as_ref()
                        .expect("pinned Built MIR terminator");
                    let call_class = match &term.kind {
                        TerminatorKind::Call { func, .. }
                        | TerminatorKind::TailCall { func, .. } => {
                            if func.constant().is_some_and(|constant| {
                                matches!(constant.const_.ty().kind(), ty::FnDef(..))
                            }) {
                                Some(1)
                            } else if matches!(func.ty(&mir.local_decls, tcx).kind(), ty::FnPtr(..))
                            {
                                Some(2)
                            } else {
                                Some(3)
                            }
                        }
                        _ => None,
                    };
                    let observed_unwind = match &term.kind {
                        TerminatorKind::UnwindTerminate(reason) => terminate_reason(*reason),
                        TerminatorKind::Drop { unwind, .. }
                        | TerminatorKind::Call { unwind, .. }
                        | TerminatorKind::Assert { unwind, .. }
                        | TerminatorKind::FalseUnwind { unwind, .. }
                        | TerminatorKind::InlineAsm { unwind, .. } => unwind_action(*unwind),
                        _ => 0,
                    };
                    OracleBlock {
                        statements: block
                            .statements
                            .iter()
                            .map(|statement| OracleStatement {
                                kind: observed_statement_kind(&statement.kind),
                                source_scope: statement.source_info.scope.as_u32(),
                                span: observed_span_chain(
                                    tcx,
                                    &self.source,
                                    statement.source_info.span,
                                ),
                            })
                            .collect(),
                        cleanup: block.is_cleanup,
                        successors: term.successors().map(|target| target.as_u32()).collect(),
                        edges: observed_edges(&term.kind),
                        terminator_kind: observed_terminator_kind(&term.kind),
                        terminator_scope: term.source_info.scope.as_u32(),
                        terminator_span: observed_span_chain(
                            tcx,
                            &self.source,
                            term.source_info.span,
                        ),
                        call_class,
                        unwind_action: observed_unwind,
                    }
                })
                .collect();
            self.bodies.push(OracleBody {
                key,
                scopes,
                blocks,
            });
        }
        Compilation::Continue
    }
}

fn oracle(source: &Path, panic_profile: PanicProfile) -> (Vec<OracleBody>, ExitCode) {
    let scratch = tempfile::tempdir().expect("private compiler output");
    let source = fs::canonicalize(source).unwrap();
    let mut argv = vec![
        std::env::current_exe()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned(),
        "--crate-name".into(),
        "libcpg_probe".into(),
        "--crate-type".into(),
        "lib".into(),
        "--edition".into(),
        "2024".into(),
        "--sysroot".into(),
        "/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu".into(),
        "--target".into(),
        "x86_64-unknown-linux-gnu".into(),
    ];
    if panic_profile == PanicProfile::ExplicitAbort {
        argv.extend(["-C".into(), "panic=abort".into()]);
    }
    argv.extend([
        "--emit".into(),
        format!("metadata={}", scratch.path().join("oracle.rmeta").display()),
        source.to_str().unwrap().to_owned(),
    ]);
    let mut callback = OracleCallbacks {
        bodies: Vec::new(),
        source,
    };
    let exit = catch_with_exit_code(|| run_compiler(&argv, &mut callback));
    (callback.bodies, exit)
}

fn assert_span_chain(
    rows: &[control::SpanFrame],
    body: u32,
    owner_kind: u8,
    primary: u32,
    secondary: u32,
    observed: &[OracleSpanFrame],
) {
    let emitted: Vec<_> = rows
        .iter()
        .filter(|frame| {
            frame.body == body
                && frame.owner_kind == owner_kind
                && frame.primary == primary
                && frame.secondary == secondary
        })
        .collect();
    assert_eq!(
        emitted.len(),
        observed.len(),
        "exact expansion-chain length"
    );
    for (depth, expected) in observed.iter().enumerate() {
        let row = emitted
            .iter()
            .find(|frame| frame.depth == depth as u16)
            .expect("consecutive expansion depth");
        assert_eq!(row.span_state, expected.state);
        assert_eq!(row.source_id, expected.source_id);
        assert_eq!((row.start, row.end), (expected.start, expected.end));
        assert_eq!(row.expansion_kind, expected.expansion_kind);
        assert_eq!(row.label, expected.label);
    }
}

fn compare(source: &[u8], panic_profile: PanicProfile) {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("unit.rs");
    fs::write(&path, source).unwrap();
    let (observed, exit) = oracle(&path, panic_profile);
    assert_eq!(exit, ExitCode::SUCCESS, "independent compiler oracle");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file_with_panic(
        path,
        PinnedCompiler::CURRENT,
        panic_profile,
    ))
    .unwrap();
    let trusted = TrustedSource {
        path_label: snapshot.canonical_path().to_str().unwrap().to_owned(),
        bytes: source.to_vec(),
    };
    let StructuralOutcome::Candidate(candidate) = prepare_control(snapshot).unwrap() else {
        panic!("full successful compiler run must yield a v2 candidate")
    };
    let rows = control::decode(
        candidate.bytes(),
        &[trusted],
        &control::ControlLimits::qualification(),
    )
    .unwrap();
    assert_eq!(
        observed.len(),
        rows.base.bodies.len(),
        "full compiler owner roster"
    );
    for body in observed {
        let actual_body = rows
            .base
            .bodies
            .iter()
            .find(|row| row.opaque_def_path_hash == body.key)
            .expect("stable pinned compiler owner identity");
        let body_id = actual_body.id;
        let scopes: Vec<_> = rows
            .scopes
            .iter()
            .filter(|row| row.body == body_id)
            .collect();
        assert_eq!(scopes.len(), body.scopes.len());
        for (index, expected) in body.scopes.iter().enumerate() {
            let row = scopes.iter().find(|row| row.scope == index as u32).unwrap();
            assert_eq!(row.parent_scope, expected.parent);
            assert_eq!(row.inlined, expected.inlined);
            let first = rows
                .span_frames
                .iter()
                .find(|frame| {
                    frame.body == body_id
                        && frame.owner_kind == 1
                        && frame.primary == index as u32
                        && frame.depth == 0
                })
                .expect("one source-scope span chain");
            assert_eq!(matches!(first.span_state, 1..=3), expected.root);
            if expected.dummy {
                assert!(matches!(first.span_state, 2 | 5));
            }
            assert_span_chain(
                &rows.span_frames,
                body_id,
                1,
                index as u32,
                0,
                &expected.span,
            );
            if let Some(callsite) = &expected.inlined_callsite {
                assert_span_chain(&rows.span_frames, body_id, 2, index as u32, 0, callsite);
            }
        }
        let blocks: Vec<_> = rows
            .blocks
            .iter()
            .filter(|row| row.body == body_id)
            .collect();
        assert_eq!(blocks.len(), body.blocks.len());
        for (index, expected) in body.blocks.iter().enumerate() {
            let block_id = index as u32;
            let row = blocks.iter().find(|row| row.block == block_id).unwrap();
            assert_eq!(row.statement_count as usize, expected.statements.len());
            assert_eq!(row.is_cleanup, expected.cleanup);
            for (statement_index, observed) in expected.statements.iter().enumerate() {
                let statement = rows
                    .statements
                    .iter()
                    .find(|row| {
                        row.body == body_id
                            && row.block == block_id
                            && row.index == statement_index as u32
                    })
                    .expect("every pinned Built-MIR statement has a typed row");
                assert_eq!(statement.kind, observed.kind);
                assert_eq!(statement.source_scope, observed.source_scope);
                assert_span_chain(
                    &rows.span_frames,
                    body_id,
                    3,
                    block_id,
                    statement_index as u32,
                    &observed.span,
                );
            }
            let term = rows
                .terminators
                .iter()
                .find(|row| row.body == body_id && row.block == block_id)
                .unwrap();
            assert_eq!(term.kind, expected.terminator_kind);
            assert_eq!(term.source_scope, expected.terminator_scope);
            assert_eq!(
                term.observed_target_count as usize,
                expected
                    .edges
                    .iter()
                    .filter(|edge| !matches!(edge.role, 5 | 8 | 10 | 15 | 17))
                    .count(),
                "non-unwind targets observed from pinned MIR fields"
            );
            assert_span_chain(
                &rows.span_frames,
                body_id,
                4,
                block_id,
                0,
                &expected.terminator_span,
            );
            assert_eq!(
                expected.call_class,
                (term.call_class != 0).then_some(term.call_class)
            );
            assert_eq!(
                term.unwind_action, expected.unwind_action,
                "exact pinned-rustc unwind classification"
            );
            let emitted_edges: Vec<_> = rows
                .edges
                .iter()
                .filter(|row| row.body == body_id && row.from_block == block_id)
                .collect();
            assert_eq!(emitted_edges.len(), expected.edges.len());
            for (ordinal, expected_edge) in expected.edges.iter().enumerate() {
                let row = emitted_edges
                    .iter()
                    .find(|row| row.ordinal == ordinal as u32)
                    .expect("canonical edge ordinal");
                assert_eq!(row.target_block, expected_edge.target);
                assert_eq!(row.role, expected_edge.role);
                assert_eq!(row.operational, expected_edge.operational);
                assert_eq!(row.switch_value, expected_edge.switch_value);
            }
            let mut targets = expected.successors.clone();
            let mut emitted: Vec<_> = rows
                .edges
                .iter()
                .filter(|row| row.body == body_id && row.from_block == block_id)
                .map(|row| row.target_block)
                .collect();
            targets.sort_unstable();
            emitted.sort_unstable();
            assert_eq!(emitted, targets, "exact pinned-rustc successor multiset");
        }
    }
}

#[test]
fn independent_pinned_oracle_matches_control_roster_successors_and_source_scopes() {
    for source in [
        b"pub fn branch(x: bool) -> u32 { if x { 1 } else { 2 } }\n".as_slice(),
        b"fn direct(x: u32) -> u32 { x + 1 } pub fn call(x: u32) -> u32 { direct(x) }\n".as_slice(),
        b"pub fn indirect(f: fn(u32) -> u32, x: u32) -> u32 { f(x) }\n".as_slice(),
        b"pub fn looped(mut x: u32, a: &[u32]) -> u32 { while x > 0 { x -= 1; } a[x as usize] }\n"
            .as_slice(),
        b"pub fn closure(x: u32) -> u32 { let f = |y| x + y; f(2) }\n".as_slice(),
        b"pub fn panic_path() { panic!(\"expected\"); }\n".as_slice(),
    ] {
        compare(source, PanicProfile::DefaultUnwind);
    }
    let local_c_abi = b"pub extern \"C\" fn terminating() { panic!(\"expected\"); }\n";
    compare(local_c_abi, PanicProfile::DefaultUnwind);
    compare(local_c_abi, PanicProfile::ExplicitAbort);
}
