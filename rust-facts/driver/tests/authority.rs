#![feature(rustc_private)]
//! Executable properties translated from RustFactsSourceAuthority.tla/.v.

extern crate rustc_driver;

use libcpg_rust_fact_driver::{
    AdmissionObservations, BuildSpec, DriverError, PinnedCompiler, SourceSnapshot,
    admit_observations,
};
use proptest::prelude::*;
use std::fs;

#[test]
fn pinned_compiler_reads_only_owned_source_and_preserves_coordinates() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let original = b"pub fn identity(x: u64) -> u64 { x }\n";
    fs::write(&path, original).expect("write original");
    let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
    let snapshot = SourceSnapshot::capture(&spec).expect("capture original");
    fs::write(&path, b"this is not Rust\n").expect("mutate source");
    fs::write(&path, original).expect("restore original");
    let prepared = libcpg_rust_fact_driver::prepare(snapshot).expect("compile owned bytes");
    assert_eq!(prepared.snapshot().bytes(), original);
    assert_eq!(prepared.source().byte_length(), original.len() as u64);
    assert_eq!(prepared.source().byte_range(), (0, original.len() as u64));
    assert_eq!(prepared.source().sha256(), prepared.snapshot().digest());
    assert_eq!(prepared.compiler(), PinnedCompiler::CURRENT);
    assert_eq!(prepared.target(), PinnedCompiler::CURRENT.host);
    assert!(prepared.explicit_cfg().is_empty());
    assert!(
        prepared
            .effective_cfg()
            .iter()
            .any(|(key, value)| key == "target_arch" && value.as_deref() == Some("x86_64"))
    );
    assert_eq!(prepared.rustc_binary_sha256().len(), 64);
    assert_eq!(
        prepared.loaded_driver_sha256(),
        "7e6f797b101d89f250df2743542411e2929d69e756b7a9f0796697ef6fffd6e9"
    );
    assert_eq!(
        prepared.loaded_llvm_sha256(),
        "6497dfd00ef05bf213c05913e4de73d9c6e688c4ad34dec791f6a8ddb90ec506"
    );
    assert_eq!(
        prepared.argv().last().map(String::as_str),
        path.canonicalize()
            .ok()
            .and_then(|p| p.to_str().map(str::to_owned))
            .as_deref()
    );
}

#[test]
fn live_path_corruption_during_compilation_cannot_change_owned_bytes() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let original = b"pub fn identity(x: u64) -> u64 { x }\n";
    fs::write(&path, original).expect("write original");
    let snapshot =
        SourceSnapshot::capture(&BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT))
            .expect("capture original");
    fs::write(&path, b"this is not Rust\n").expect("corrupt live path");
    let prepared = libcpg_rust_fact_driver::prepare(snapshot).expect("compile owned source");
    assert_eq!(prepared.snapshot().bytes(), original);
    fs::write(&path, original).expect("restore live path");
}

#[test]
fn exact_identity_target_and_cfg_policy_reject_mismatches() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    fs::write(&path, b"pub fn unit() {}\n").expect("source");
    let mut spec = BuildSpec::one_file(path, PinnedCompiler::CURRENT);
    spec.compiler.release = "0.0.0";
    assert!(matches!(
        SourceSnapshot::capture(&spec),
        Err(DriverError::CompilerMismatch)
    ));
    spec.compiler = PinnedCompiler::CURRENT;
    spec.target = "wasm32-unknown-unknown".into();
    assert!(matches!(
        SourceSnapshot::capture(&spec),
        Err(DriverError::UnsupportedMode)
    ));
    spec.target = PinnedCompiler::CURRENT.host.into();
    spec.explicit_cfg.push("feature=unreviewed".into());
    assert!(matches!(
        SourceSnapshot::capture(&spec),
        Err(DriverError::UnsupportedMode)
    ));
}

#[test]
fn unsupported_external_source_forms_reject_before_compiler() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
    for sample in [
        "mod outside;\n",
        "mod inside {}\n",
        "pub fn value() { include!(\"missing.rs\"); }\n",
        "pub fn value() { r#include!(\"missing.rs\"); }\n",
        "pub fn value() { include_str!(\"missing.txt\"); }\n",
        "pub fn value() { include_bytes!(\"missing.bin\"); }\n",
        "pub fn value() { env!(\"OUT_DIR\"); }\n",
        "pub fn value() { r#env!(\"OUT_DIR\"); }\n",
        "extern crate anything;\n",
        "#[proc_macro] pub fn item() {}\n",
        "#[derive(Clone)] struct Item;\n",
    ] {
        fs::write(&path, sample).expect("write sample");
        assert!(
            matches!(
                SourceSnapshot::capture(&spec),
                Err(DriverError::UnsupportedSourceConstruct)
            ),
            "sample: {sample}"
        );
    }
    fs::write(
        &path,
        "pub fn text() -> &'static str { \"mod include!\" }\n",
    )
    .expect("write string literal");
    assert!(SourceSnapshot::capture(&spec).is_ok());
    let build_path = temp.path().join("build.rs");
    fs::write(&build_path, "fn main() {}\n").expect("write build script");
    assert!(matches!(
        SourceSnapshot::capture(&BuildSpec::one_file(build_path, PinnedCompiler::CURRENT)),
        Err(DriverError::UnsupportedMode)
    ));
    std::os::unix::fs::symlink(temp.path().join("build.rs"), temp.path().join("alias.rs"))
        .expect("create build-script alias");
    assert!(matches!(
        SourceSnapshot::capture(&BuildSpec::one_file(
            temp.path().join("alias.rs"),
            PinnedCompiler::CURRENT
        )),
        Err(DriverError::UnsupportedMode)
    ));
}

#[test]
fn typecheck_failure_does_not_yield_prepared_context() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    fs::write(&path, b"pub fn value() -> u32 { missing }\n").expect("write invalid source");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
        .expect("capture syntactically valid source");
    assert!(matches!(
        libcpg_rust_fact_driver::prepare(snapshot),
        Err(DriverError::CompilerFailed)
    ));
}

#[test]
fn deep_path_and_owned_teardown_are_stack_safe() {
    let temp = tempfile::tempdir().expect("private source directory");
    let mut directory = temp.path().to_path_buf();
    for depth in 0..96 {
        directory.push(format!("segment_{depth:03}"));
        fs::create_dir(&directory).expect("create deep component");
    }
    let path = directory.join("unit.rs");
    fs::write(&path, b"pub fn unit() {}\n").expect("write deep source");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
        .expect("capture deep source");
    let prepared = libcpg_rust_fact_driver::prepare(snapshot).expect("compile deep source");
    std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || drop(prepared))
        .expect("small-stack worker")
        .join()
        .expect("owned teardown within 64 KiB");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Rocq admit_sound, admit_complete and path_restoration_is_not_authority.
    #[test]
    fn every_gate_is_necessary_and_together_sufficient(flags in prop::array::uniform6(any::<bool>())) {
        let got = admit_observations(AdmissionObservations::from(flags));
        prop_assert_eq!(got, flags.into_iter().all(std::convert::identity));
    }

    // Rocq owned_read_ignores_path_mutations: after snapshot, the live file is not authority.
    #[test]
    fn owned_snapshot_is_stable_through_path_rewrites(
        first in "[ -~]{0,256}",
        second in "[ -~]{0,256}"
    ) {
        let temp = tempfile::tempdir().expect("private source directory");
        let path = temp.path().join("unit.rs");
        let first = format!("//{first}\n");
        let second = format!("//{second}\n");
        fs::write(&path, first.as_bytes()).expect("write original");
        let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
        let snapshot = SourceSnapshot::capture(&spec).expect("capture valid ASCII");
        fs::write(&path, second.as_bytes()).expect("mutate source");
        fs::write(&path, first.as_bytes()).expect("restore source");
        prop_assert_eq!(snapshot.bytes(), first.as_bytes());
    }
}

#[test]
fn all_boolean_admission_combinations_are_checked() {
    for mask in 0u8..64 {
        let flags = std::array::from_fn(|i| (mask & (1 << i)) != 0);
        assert_eq!(
            admit_observations(AdmissionObservations::from(flags)),
            mask == 63
        );
    }
}

#[test]
fn invalid_source_representations_fail_closed() {
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
    for bytes in [
        b"\xef\xbb\xbffn main() {}".as_slice(),
        b"fn main() {}\r\n".as_slice(),
        b"\xff".as_slice(),
    ] {
        fs::write(&path, bytes).expect("write invalid source");
        assert!(matches!(
            SourceSnapshot::capture(&spec),
            Err(DriverError::SourceRepresentation)
        ));
    }
}

#[test]
fn source_byte_cap_is_inclusive_and_one_byte_over_rejects() {
    const CAP: usize = 4 * 1024 * 1024;
    let temp = tempfile::tempdir().expect("private source directory");
    let path = temp.path().join("unit.rs");
    let spec = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
    let mut bytes = vec![b'a'; CAP];
    bytes[..2].copy_from_slice(b"//");
    fs::write(&path, &bytes).expect("write at cap");
    assert_eq!(
        SourceSnapshot::capture(&spec)
            .expect("capture at cap")
            .bytes()
            .len(),
        CAP
    );
    bytes.push(b'a');
    fs::write(&path, bytes).expect("write one byte over cap");
    assert!(matches!(
        SourceSnapshot::capture(&spec),
        Err(DriverError::SourceTooLarge)
    ));
}
