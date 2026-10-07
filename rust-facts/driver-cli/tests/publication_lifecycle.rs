//! Actual fixed-binary refinement tests for RustFactsPublication.tla/.v.
#![feature(rustc_private)]

extern crate rustc_driver;

use libcpg_rust_fact_driver::{verify_control_published, verify_published};
use libcpg_rust_fact_wire::{Limits, TrustedSource, control, decode};
use sha2::{Digest, Sha256};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_libcpg-rust-fact-cli");

fn fixture(source: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temporary = tempfile::tempdir().expect("private fixture root");
    let source_path = temporary.path().join("unit.rs");
    let output_dir = temporary.path().join("out");
    fs::write(&source_path, source).unwrap();
    fs::create_dir(&output_dir).unwrap();
    fs::set_permissions(&output_dir, fs::Permissions::from_mode(0o700)).unwrap();
    (temporary, source_path, output_dir)
}

fn publish(source: &Path, output_dir: &Path, timeout_ms: Option<u64>) -> Output {
    let mut command = Command::new(BINARY);
    // Cargo injects this integration-test-only executable locator. It is not
    // part of the admitted compiler identity or a deployed driver process.
    command.env_remove("CARGO_BIN_EXE_libcpg-rust-fact-cli");
    command.arg("--publish").arg(source).arg(output_dir);
    if let Some(milliseconds) = timeout_ms {
        command.arg("--timeout-ms").arg(milliseconds.to_string());
    }
    command.output().expect("fixed driver executable")
}

fn publish_control(source: &Path, output_dir: &Path) -> Output {
    Command::new(BINARY)
        .env_remove("CARGO_BIN_EXE_libcpg-rust-fact-cli")
        .arg("--publish-control")
        .arg(source)
        .arg(output_dir)
        .output()
        .expect("fixed control driver executable")
}

fn complete_files(directory: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_string_lossy().ends_with(".complete") {
            files.push(entry.path());
        }
    }
    files.sort_unstable();
    files
}

fn worker_digest() -> [u8; 32] {
    let metadata = fs::metadata(BINARY).unwrap();
    assert!(metadata.len() <= 512 * 1024 * 1024);
    Sha256::digest(fs::read(BINARY).unwrap()).into()
}

#[test]
fn successful_full_compile_atomically_publishes_verifiable_receipt() {
    let source = b"pub fn value() -> u32 { 7 }\n";
    let (_temporary, source_path, output_dir) = fixture(source);
    let output = publish(&source_path, &output_dir, None);
    assert!(
        output.status.success(),
        "status={:?} stdout={} stderr={}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("COMPLETE path="));
    let files = complete_files(&output_dir);
    assert_eq!(files.len(), 1, "one atomic Complete name");
    let trusted = TrustedSource {
        path_label: fs::canonicalize(&source_path)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned(),
        bytes: source.to_vec(),
    };
    let published = verify_published(&files[0], &trusted, worker_digest()).unwrap();
    assert_eq!(published.path(), files[0]);
    assert!(fs::metadata(&files[0]).unwrap().len() <= 144 + 4 * 1024 * 1024);
    assert!(fs::read_dir(&output_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".libcpg-rf-stage-")
    }));
    let mut wrong = trusted.clone();
    wrong.bytes[0] ^= 1;
    assert!(verify_published(&files[0], &wrong, worker_digest()).is_err());
    let original = fs::read(&files[0]).unwrap();
    let mut wrong_source_receipt = original.clone();
    wrong_source_receipt[48..80].copy_from_slice(&Sha256::digest(&wrong.bytes));
    fs::write(&files[0], wrong_source_receipt).unwrap();
    assert!(
        verify_published(&files[0], &wrong, worker_digest()).is_err(),
        "matching the receipt digest must not bypass the shared wire/source check"
    );
    let mut tampered = original;
    tampered[80] ^= 1;
    fs::write(&files[0], tampered).unwrap();
    assert!(verify_published(&files[0], &trusted, worker_digest()).is_err());
}

#[test]
fn control_v2_publishes_only_a_separately_verifiable_canonical_receipt() {
    let source = b"pub fn branch(x: bool) -> u32 { if x { 1 } else { 2 } }\n";
    let (_temporary, source_path, output_dir) = fixture(source);
    let output = publish_control(&source_path, &output_dir);
    assert!(output.status.success(), "{output:?}");
    let files = complete_files(&output_dir);
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().ends_with(".control.complete"));
    let trusted = TrustedSource {
        path_label: fs::canonicalize(&source_path)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned(),
        bytes: source.to_vec(),
    };
    assert_eq!(
        verify_control_published(&files[0], &trusted, worker_digest())
            .unwrap()
            .path(),
        files[0]
    );
    assert!(verify_published(&files[0], &trusted, worker_digest()).is_err());
    let receipt = fs::read(&files[0]).unwrap();
    let artifact = control::decode(
        &receipt[144..],
        std::slice::from_ref(&trusted),
        &control::ControlLimits::qualification(),
    )
    .unwrap();
    assert!(artifact.terminators.iter().any(|term| term.kind == 2));
    assert!(artifact.edges.iter().any(|edge| edge.role == 2));
    assert!(artifact.edges.iter().any(|edge| edge.role == 3));
    let mut wrong = trusted;
    wrong.bytes[0] ^= 1;
    assert!(verify_control_published(&files[0], &wrong, worker_digest()).is_err());
}

#[test]
fn control_v2_compiler_failure_cannot_publish() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn bad() -> u32 { absent }\n");
    let output = publish_control(&source_path, &output_dir);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("CompilerFailed"));
    assert!(complete_files(&output_dir).is_empty());
}

#[test]
fn copy_and_move_publish_only_after_full_compile_with_verifiable_sites() {
    for (source, expected_relation) in [
        (
            b"pub fn copy(x: u32) -> u32 { let y = x; y }\n".as_slice(),
            1,
        ),
        (
            b"pub struct Owned(pub String); pub fn move_once(x: Owned) -> Owned { let y = x; y }\n"
                .as_slice(),
            2,
        ),
    ] {
        let (_temporary, source_path, output_dir) = fixture(source);
        let output = publish(&source_path, &output_dir, None);
        assert!(output.status.success(), "{output:?}");
        let files = complete_files(&output_dir);
        assert_eq!(files.len(), 1);
        let trusted = TrustedSource {
            path_label: fs::canonicalize(&source_path)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned(),
            bytes: source.to_vec(),
        };
        let published = verify_published(&files[0], &trusted, worker_digest()).unwrap();
        assert_eq!(published.path(), files[0]);
        let receipt = fs::read(&files[0]).unwrap();
        let artifact = decode(&receipt[144..], &[trusted], &Limits::local_test()).unwrap();
        assert!(
            artifact
                .sites
                .iter()
                .any(|site| site.relation == expected_relation)
        );
    }
}

#[test]
fn compiler_failure_after_provisional_scan_never_publishes() {
    let source = b"pub struct NotCopy(pub String); pub fn invalid(x: NotCopy) { let y = x; let z = x; drop((y, z)); }\n";
    let (_temporary, source_path, output_dir) = fixture(source);
    let output = publish(&source_path, &output_dir, None);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("CompilerFailed"));
    assert!(complete_files(&output_dir).is_empty());
}

#[test]
fn bounded_timeout_reaps_worker_and_leaves_no_complete_file() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn value() -> u32 { 7 }\n");
    let output = publish(&source_path, &output_dir, Some(1));
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Timeout"));
    assert!(complete_files(&output_dir).is_empty());
}

#[test]
fn sigterm_cancels_before_commit_and_restart_cleans_staging() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn value() -> u32 { 7 }\n");
    let child = Command::new(BINARY)
        .env_remove("CARGO_BIN_EXE_libcpg-rust-fact-cli")
        .arg("--publish")
        .arg(&source_path)
        .arg(&output_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let lock_path = output_dir.join(".libcpg-rf.lock");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !lock_path.exists() {
        assert!(
            Instant::now() < deadline,
            "supervisor did not enter private output"
        );
        thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: child.id is a live child process created above; the supervisor
    // installs SIGTERM before entering its bounded worker loop.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGTERM) }, 0);
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Cancelled"));
    assert!(complete_files(&output_dir).is_empty());
    let stale = output_dir.join(".libcpg-rf-stage-restart.tmp");
    fs::write(&stale, b"provisional and incomplete").unwrap();
    let output = publish(&source_path, &output_dir, Some(1));
    assert_eq!(output.status.code(), Some(3));
    assert!(
        !stale.exists(),
        "restart must remove only task-owned staging"
    );
    assert!(complete_files(&output_dir).is_empty());
}

#[test]
fn unsafe_output_directory_and_unadmitted_timeout_fail_closed() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn value() -> u32 { 7 }\n");
    fs::set_permissions(&output_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let output = publish(&source_path, &output_dir, None);
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stdout).contains("InvalidOutput"));
    assert!(complete_files(&output_dir).is_empty());
    let output = publish(&source_path, &output_dir, Some(300_001));
    assert_eq!(output.status.code(), Some(2));
    assert!(complete_files(&output_dir).is_empty());
}

#[test]
fn real_sigkill_then_restart_does_not_promote_provisional_state() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn value() -> u32 { 7 }\n");
    let mut child = Command::new(BINARY)
        .env_remove("CARGO_BIN_EXE_libcpg-rust-fact-cli")
        .arg("--publish")
        .arg(&source_path)
        .arg(&output_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !output_dir.join(".libcpg-rf.lock").exists() {
        assert!(Instant::now() < deadline, "supervisor did not enter output");
        thread::sleep(Duration::from_millis(1));
    }
    // SAFETY: the target is the live child just spawned by this test.
    assert_eq!(unsafe { libc::kill(child.id() as i32, libc::SIGKILL) }, 0);
    assert!(!child.wait().unwrap().success());
    assert!(complete_files(&output_dir).is_empty());
    let restart = publish(&source_path, &output_dir, None);
    assert!(restart.status.success(), "{restart:?}");
    assert_eq!(complete_files(&output_dir).len(), 1);
    assert!(fs::read_dir(&output_dir).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".libcpg-rf-stage-")
    }));
}

#[test]
fn actual_output_entry_cap_fails_before_worker_or_complete() {
    let (_temporary, source_path, output_dir) = fixture(b"pub fn value() -> u32 { 7 }\n");
    for index in 0..127 {
        fs::write(output_dir.join(format!("retained-{index}")), b"").unwrap();
    }
    let output = publish(&source_path, &output_dir, None);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("OutputLimit"));
    assert!(complete_files(&output_dir).is_empty());
}
