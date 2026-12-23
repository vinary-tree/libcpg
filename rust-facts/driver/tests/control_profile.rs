//! Pinned-rustc v2 known-answer fixtures. The expected control observations
//! are stated independently of the driver's row-producing implementation.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    BuildSpec, DriverError, IncompleteReason, PanicProfile, PinnedCompiler, SourceSnapshot,
    StructuralOutcome, prepare_control, prepare_structural,
};
use libcpg_rust_fact_wire::{TrustedSource, control};
use std::fs;

fn compile(source: &[u8]) -> (StructuralOutcome, TrustedSource) {
    compile_with_panic(source, PanicProfile::DefaultUnwind)
}

fn compile_with_panic(
    source: &[u8],
    panic_profile: PanicProfile,
) -> (StructuralOutcome, TrustedSource) {
    let directory = tempfile::tempdir().expect("private fixture");
    let path = directory.path().join("unit.rs");
    fs::write(&path, source).expect("write fixture");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file_with_panic(
        path,
        PinnedCompiler::CURRENT,
        panic_profile,
    ))
    .expect("pinned source");
    let trusted = TrustedSource {
        path_label: snapshot
            .canonical_path()
            .to_str()
            .expect("UTF-8 path")
            .to_owned(),
        bytes: source.to_vec(),
    };
    (
        prepare_control(snapshot).expect("typed v2 outcome"),
        trusted,
    )
}

#[test]
fn pinned_control_fixtures_cover_branch_loop_calls_closures_and_unwind() {
    let fixtures: &[(&[u8], &[u16], &[u16])] = &[
        (b"pub fn value() -> u32 { 7 }\n", &[5], &[]),
        (
            b"pub fn branch(x: bool) -> u32 { if x { 1 } else { 2 } }\n",
            &[2, 5],
            &[2, 3],
        ),
        (
            b"pub fn count(mut x: u32) -> u32 { while x > 0 { x -= 1; } x }\n",
            &[1, 2, 5],
            &[1, 2, 3],
        ),
        (
            b"fn direct(x: u32) -> u32 { x + 1 } pub fn call(x: u32) -> u32 { direct(x) }\n",
            &[8],
            &[7],
        ),
        (
            b"pub fn indirect(f: fn(u32) -> u32, x: u32) -> u32 { f(x) }\n",
            &[8],
            &[7],
        ),
        (
            b"pub fn closure(x: u32) -> u32 { let f = |y| x + y; f(2) }\n",
            &[8],
            &[7],
        ),
        (
            b"pub fn check(x: usize, a: &[u32]) -> u32 { a[x] }\n",
            &[10],
            &[9],
        ),
    ];
    for (source, expected_terms, expected_roles) in fixtures {
        let (outcome, trusted) = compile(source);
        let StructuralOutcome::Candidate(candidate) = outcome else {
            panic!(
                "successful pinned fixture must produce v2 candidate: {}",
                String::from_utf8_lossy(source)
            );
        };
        let artifact = control::decode(
            candidate.bytes(),
            std::slice::from_ref(&trusted),
            &control::ControlLimits::qualification(),
        )
        .expect("v2 decoder accepts candidate");
        assert_eq!(artifact.base.bodies.len(), artifact.control_ledgers.len());
        assert_eq!(artifact.base.bodies.len(), candidate.bodies().len());
        assert_eq!(artifact.blocks.len(), artifact.terminators.len());
        for kind in *expected_terms {
            assert!(
                artifact.terminators.iter().any(|term| term.kind == *kind),
                "missing terminator {kind} in {}",
                String::from_utf8_lossy(source)
            );
        }
        for role in *expected_roles {
            assert!(
                artifact.edges.iter().any(|edge| edge.role == *role),
                "missing edge role {role} in {}",
                String::from_utf8_lossy(source)
            );
        }
        if source.starts_with(b"pub fn branch") {
            assert!(
                artifact
                    .terminators
                    .iter()
                    .any(|term| term.kind == 2 && term.switch_type == 1 && term.switch_bits == 1)
            );
        }
        if source.starts_with(b"fn direct") {
            assert!(artifact.terminators.iter().any(|term| term.kind == 8
                && term.call_class == 1
                && term.declared_fn_def_hash != [0; 16]));
        }
        if source.starts_with(b"pub fn indirect") {
            assert!(artifact.terminators.iter().any(|term| term.kind == 8
                && term.call_class == 2
                && term.declared_fn_def_hash == [0; 16]));
        }
        assert!(
            artifact
                .scopes
                .iter()
                .all(|scope| scope.parent_scope.is_none_or(|parent| parent < scope.scope))
        );
        assert_eq!(
            control::encode(
                &artifact,
                &[trusted],
                &control::ControlLimits::qualification()
            )
            .unwrap(),
            candidate.bytes()
        );
    }
}

#[test]
fn failed_full_compile_never_yields_control_candidate() {
    let (outcome, _) = compile(b"pub fn bad() -> i32 { missing_name }\n");
    assert!(matches!(
        outcome,
        StructuralOutcome::Incomplete {
            reason: IncompleteReason::CompilerFailed,
            ..
        }
    ));
}

#[test]
fn v1_and_v2_producers_remain_separate() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("unit.rs");
    fs::write(&path, b"pub fn value() -> u32 { 7 }\n").unwrap();
    let spec = BuildSpec::one_file(path, PinnedCompiler::CURRENT);
    let a = prepare_structural(SourceSnapshot::capture(&spec).unwrap()).unwrap();
    let b = prepare_control(SourceSnapshot::capture(&spec).unwrap()).unwrap();
    let (StructuralOutcome::Candidate(a), StructuralOutcome::Candidate(b)) = (a, b) else {
        panic!("both pinned modes must reach candidates")
    };
    assert_ne!(a.bytes(), b.bytes());
    let trusted = TrustedSource {
        path_label: a
            .prepared()
            .source()
            .canonical_path()
            .to_str()
            .unwrap()
            .to_owned(),
        bytes: b"pub fn value() -> u32 { 7 }\n".to_vec(),
    };
    assert!(
        control::decode(
            a.bytes(),
            std::slice::from_ref(&trusted),
            &control::ControlLimits::qualification()
        )
        .is_err()
    );
    assert!(
        libcpg_rust_fact_wire::decode(
            b.bytes(),
            &[trusted],
            &libcpg_rust_fact_wire::Limits::local_test()
        )
        .is_err()
    );
}

#[test]
fn pinned_panic_macro_source_is_explicit_observation() {
    let source = b"pub fn unwinding() { panic!(\"stop\"); }\n";
    let (outcome, trusted) = compile(source);
    let StructuralOutcome::Candidate(candidate) = outcome else {
        panic!("pinned built-in macro/panic fixture must form a control candidate")
    };
    let artifact = control::decode(
        candidate.bytes(),
        &[trusted],
        &control::ControlLimits::qualification(),
    )
    .unwrap();
    assert!(
        artifact.terminators.iter().any(|term| term.kind == 8),
        "panic expansion must retain a compiler-observed call: {:?}",
        artifact.terminators
    );
    assert!(
        artifact
            .span_frames
            .iter()
            .any(|frame| frame.depth > 0 && frame.expansion_kind != 0),
        "macro expansion frames must be explicit, not silently mapped to local source"
    );
    assert!(
        artifact
            .span_frames
            .iter()
            .any(|frame| frame.span_state != 1),
        "non-exact source states must remain explicit"
    );
}

#[test]
fn source_profile_rejects_external_abi_and_source_generating_macros() {
    for source in [
        b"extern \"C\" { fn imported(); }\n".as_slice(),
        b"extern crate std;\n".as_slice(),
        b"macro_rules! stop { () => { panic!(\"stop\") }; } pub fn f() { stop!() }\n".as_slice(),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("unit.rs");
        fs::write(&path, source).unwrap();
        assert!(matches!(
            SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT)),
            Err(DriverError::UnsupportedSourceConstruct)
        ));
    }
}

#[test]
fn pinned_local_c_abi_and_abort_modes_are_executed_and_identity_separated() {
    let source = b"pub extern \"C\" fn terminating() { panic!(\"stop\") }\n";
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("unit.rs");
    fs::write(&path, source).unwrap();
    let mut identities = Vec::new();
    for profile in [PanicProfile::DefaultUnwind, PanicProfile::ExplicitAbort] {
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file_with_panic(
            path.clone(),
            PinnedCompiler::CURRENT,
            profile,
        ))
        .expect("local C ABI definition is owned source");
        let trusted = TrustedSource {
            path_label: snapshot.canonical_path().to_str().unwrap().to_owned(),
            bytes: source.to_vec(),
        };
        let StructuralOutcome::Candidate(candidate) = prepare_control(snapshot).unwrap() else {
            panic!("full pinned compiler must yield a candidate for both closed panic profiles")
        };
        let argv = candidate.prepared().argv();
        assert_eq!(
            argv.windows(2).any(|pair| pair == ["-C", "panic=abort"]),
            profile == PanicProfile::ExplicitAbort
        );
        let artifact = control::decode(
            candidate.bytes(),
            &[trusted],
            &control::ControlLimits::qualification(),
        )
        .unwrap();
        assert!(!artifact.base.bodies.is_empty());
        assert!(artifact.terminators.iter().any(|term| term.kind == 8));
        identities.push(candidate.bytes()[64..96].to_vec());
    }
    assert_ne!(
        identities[0], identities[1],
        "mode is part of unit identity"
    );
}
