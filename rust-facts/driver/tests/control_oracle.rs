//! Independent pinned-rustc observation oracle for the v2 producer.
//! This callback never calls the driver's scanner or the v2 encoder. It
//! compares compiler-owned roster, scopes, blocks, successors and call forms
//! with separately compiled and decoded producer output.
#![feature(rustc_private)]

extern crate rustc_driver;
extern crate rustc_interface;
extern crate rustc_middle;

use libcpg_rust_fact_driver::{
    BuildSpec, PinnedCompiler, SourceSnapshot, StructuralOutcome, prepare_control,
};
use libcpg_rust_fact_wire::{TrustedSource, control};
use rustc_driver::{Callbacks, Compilation, catch_with_exit_code, run_compiler};
use rustc_interface::interface::Compiler;
use rustc_middle::mir::{MirPhase, TerminatorKind, UnwindAction, UnwindTerminateReason};
use rustc_middle::ty::{self, TyCtxt};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

#[derive(Debug)]
struct OracleScope {
    parent: Option<u32>,
    root: bool,
    dummy: bool,
}

#[derive(Debug)]
struct OracleBlock {
    statements: u32,
    cleanup: bool,
    successors: Vec<u32>,
    call_class: Option<u8>,
    unwind_action: u8,
}

#[derive(Debug)]
struct OracleBody {
    key: [u8; 16],
    scopes: Vec<OracleScope>,
    blocks: Vec<OracleBlock>,
}

#[derive(Default)]
struct OracleCallbacks {
    bodies: Vec<OracleBody>,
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
                        statements: u32::try_from(block.statements.len()).expect("fixture bound"),
                        cleanup: block.is_cleanup,
                        successors: term.successors().map(|target| target.as_u32()).collect(),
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

fn oracle(source: &Path) -> (Vec<OracleBody>, ExitCode) {
    let scratch = tempfile::tempdir().expect("private compiler output");
    let source = fs::canonicalize(source).unwrap();
    let argv = vec![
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
        "--emit".into(),
        format!("metadata={}", scratch.path().join("oracle.rmeta").display()),
        source.to_str().unwrap().to_owned(),
    ];
    let mut callback = OracleCallbacks::default();
    let exit = catch_with_exit_code(|| run_compiler(&argv, &mut callback));
    (callback.bodies, exit)
}

fn compare(source: &[u8]) {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("unit.rs");
    fs::write(&path, source).unwrap();
    let (observed, exit) = oracle(&path);
    assert_eq!(exit, ExitCode::SUCCESS, "independent compiler oracle");
    let snapshot =
        SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT)).unwrap();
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
            assert_eq!(row.statement_count, expected.statements);
            assert_eq!(row.is_cleanup, expected.cleanup);
            assert_eq!(
                rows.statements
                    .iter()
                    .filter(|row| row.body == body_id && row.block == block_id)
                    .count(),
                expected.statements as usize
            );
            let term = rows
                .terminators
                .iter()
                .find(|row| row.body == body_id && row.block == block_id)
                .unwrap();
            assert_eq!(
                expected.call_class,
                (term.call_class != 0).then_some(term.call_class)
            );
            assert_eq!(
                term.unwind_action, expected.unwind_action,
                "exact pinned-rustc unwind classification"
            );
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
        compare(source);
    }
}
