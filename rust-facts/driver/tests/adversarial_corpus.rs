//! Independent adversarial controls for the isolated one-file driver.
//!
//! Compiler-internal recursion is not tested on the 64 KiB thread. The
//! bounded-stack case exercises only snapshot capture and lexical screening,
//! which are owned by this crate.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    BuildSpec, DriverError, IncompleteReason, PinnedCompiler, SourceSnapshot, StructuralOutcome,
    prepare_structural,
};
use libcpg_rust_fact_wire::{Limits, TrustedSource, decode, encode};
use sha2::{Digest, Sha256};
use std::fs;

#[test]
fn source_aba_keeps_each_owned_snapshot_and_rejects_unadmitted_build_changes() {
    const A: &[u8] = b"pub fn alpha() -> u32 { 7 }\n";
    const B: &[u8] = b"pub fn beta() -> u32 { 9 }\n";
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);

    fs::write(&path, A).unwrap();
    let a_before = SourceSnapshot::capture(&spec).unwrap();
    fs::write(&path, B).unwrap();
    let b = SourceSnapshot::capture(&spec).unwrap();
    fs::write(&path, A).unwrap();
    let a_after = SourceSnapshot::capture(&spec).unwrap();

    assert_eq!(a_before.bytes(), A);
    assert_eq!(b.bytes(), B);
    assert_eq!(a_after.bytes(), A);
    let expected_a: [u8; 32] = Sha256::digest(A).into();
    let expected_b: [u8; 32] = Sha256::digest(B).into();
    assert_eq!(a_before.digest(), expected_a);
    assert_eq!(b.digest(), expected_b);
    assert_eq!(a_after.digest(), a_before.digest());
    assert_ne!(b.digest(), a_before.digest());

    // These are three *separate* compiler invocations. Their temporary output
    // arguments are intentionally part of the exact build identity; only
    // within-invocation codec replay is promised to be byte-identical.
    for (snapshot, expected_source) in [(a_before, A), (b, B), (a_after, A)] {
        let StructuralOutcome::Candidate(candidate) = prepare_structural(snapshot).unwrap() else {
            panic!("zero-eligible source must reach a terminal candidate")
        };
        assert_eq!(candidate.prepared().snapshot().bytes(), expected_source);
        let trusted = TrustedSource {
            path_label: candidate
                .prepared()
                .source()
                .canonical_path()
                .to_str()
                .unwrap()
                .to_owned(),
            bytes: expected_source.to_vec(),
        };
        let artifact = decode(
            candidate.bytes(),
            std::slice::from_ref(&trusted),
            &Limits::local_test(),
        )
        .unwrap();
        assert!(artifact.sites.is_empty());
        let expected_digest: [u8; 32] = Sha256::digest(expected_source).into();
        assert_eq!(artifact.sources[0].sha256, expected_digest);
        assert_eq!(
            encode(&artifact, &[trusted], &Limits::local_test()).unwrap(),
            candidate.bytes(),
            "exact canonical replay of each admitted invocation"
        );
    }

    let mut changed = spec.clone();
    changed.compiler.commit = "0000000000000000000000000000000000000000";
    assert!(matches!(
        SourceSnapshot::capture(&changed),
        Err(DriverError::CompilerMismatch)
    ));
    changed = spec.clone();
    changed.target = "wasm32-unknown-unknown".into();
    assert!(matches!(
        SourceSnapshot::capture(&changed),
        Err(DriverError::UnsupportedMode)
    ));
    changed = spec;
    changed.explicit_cfg.push("feature=changed".into());
    assert!(matches!(
        SourceSnapshot::capture(&changed),
        Err(DriverError::UnsupportedMode)
    ));
}

#[test]
fn deep_generated_lexical_source_is_captured_and_destroyed_on_64k_stack() {
    const DEPTH: usize = 20_000;
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let mut source = String::with_capacity(2 * DEPTH + 64);
    source.push_str("pub fn depth() {\n");
    for _ in 0..DEPTH {
        source.push('{');
    }
    for _ in 0..DEPTH {
        source.push('}');
    }
    source.push_str("\n}\n");
    fs::write(&path, source.as_bytes()).unwrap();
    let expected: [u8; 32] = Sha256::digest(source.as_bytes()).into();
    let length = source.len();
    let result = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            let snapshot =
                SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
                    .expect("bounded, iterative lexical capture");
            assert_eq!(snapshot.bytes().len(), length);
            assert_eq!(snapshot.digest(), expected);
            drop(snapshot);
        })
        .expect("64 KiB owned worker");
    result.join().expect("no owned-stack overflow");
}

#[test]
fn site_and_late_compiler_failure_controls_never_form_complete_candidates() {
    for (source, reason) in [
        (
            b"pub fn copy(x: u32) -> u32 { let y = x; y }\n".as_slice(),
            IncompleteReason::EligibleSites,
        ),
        (
            b"pub struct Owned(pub String); pub fn move_once(x: Owned) -> Owned { let y = x; y }\n"
                .as_slice(),
            IncompleteReason::EligibleSites,
        ),
        (
            b"pub struct Owned(pub String); pub fn invalid(x: Owned) { let y = x; let z = x; drop((y, z)); }\n"
                .as_slice(),
            IncompleteReason::CompilerFailed,
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("unit.rs");
        fs::write(&path, source).unwrap();
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(
            path,
            PinnedCompiler::CURRENT,
        ))
        .unwrap();
        let StructuralOutcome::Incomplete { reason: got, bodies } =
            prepare_structural(snapshot).unwrap()
        else {
            panic!("unemitted site or failed compiler must not become Complete")
        };
        assert_eq!(got, reason);
        if reason == IncompleteReason::EligibleSites {
            assert!(bodies.iter().any(|body| body.ledger.visited_eligible > 0));
        }
    }
}
