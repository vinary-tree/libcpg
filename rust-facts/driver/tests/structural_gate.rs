//! Executable refinement of RustFactsStructural.tla/.v's decision predicate.
#![feature(rustc_private)]

extern crate rustc_driver;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_span;

use libcpg_rust_fact_driver::{
    BuildSpec, IncompleteReason, PinnedCompiler, SourceSnapshot, StructuralObservations,
    StructuralOutcome, prepare_structural, structural_candidate,
};
use libcpg_rust_fact_wire::{Input, Limits, Site, TrustedSource, decode, encode};
use proptest::prelude::*;
use rustc_driver::{Callbacks, Compilation, catch_with_exit_code, run_compiler};
use rustc_interface::interface::Compiler;
use rustc_middle::mir::{Operand, Rvalue, StatementKind};
use rustc_middle::ty::TyCtxt;
use rustc_span::FileName;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Debug)]
struct OracleBody {
    key: [u8; 16],
    diagnostic_name: String,
    def_path: String,
    sites: Vec<Site>,
}

struct OracleCallbacks {
    bodies: Vec<OracleBody>,
    source_path: PathBuf,
    source_len: u64,
}

impl Callbacks for OracleCallbacks {
    fn after_expansion<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        for owner in tcx.hir_body_owners() {
            assert!(tcx.is_mir_available(owner.to_def_id()));
            let hash = tcx.def_path_hash(owner.to_def_id());
            let stable = hash.stable_crate_id().as_u64();
            let local = hash.local_hash().as_u64();
            let mut key = [0_u8; 16];
            key[..8].copy_from_slice(&stable.to_le_bytes());
            key[8..].copy_from_slice(&local.to_le_bytes());
            let mut sites = Vec::new();
            let body_id = self.bodies.len() as u32;
            let mir = tcx.mir_built(owner).borrow();
            for (block_id, block) in mir.basic_blocks.iter_enumerated() {
                for (statement_index, statement) in block.statements.iter().enumerate() {
                    let StatementKind::Assign(assignment) = &statement.kind else {
                        continue;
                    };
                    let (_, Rvalue::Use(operand, _)) = &**assignment else {
                        continue;
                    };
                    let (place, relation) = match operand {
                        Operand::Copy(place) => (place, 1),
                        Operand::Move(place) => (place, 2),
                        _ => continue,
                    };
                    if !place.projection.is_empty() {
                        continue;
                    }
                    let span = statement.source_info.span;
                    if span.is_dummy() || !span.ctxt().is_root() {
                        continue;
                    }
                    let file = tcx.sess.source_map().lookup_source_file(span.lo());
                    if !matches!(&file.name, FileName::Real(name)
                        if name.local_path() == Some(self.source_path.as_path()))
                    {
                        continue;
                    }
                    let start = u64::from(span.lo().0 - file.start_pos.0);
                    let end = u64::from(span.hi().0 - file.start_pos.0);
                    if start > end || end > self.source_len {
                        continue;
                    }
                    sites.push(Site {
                        body_id,
                        basic_block: block_id.as_u32(),
                        statement_index: statement_index as u32,
                        operand_index: 0,
                        local_id: place.local.as_u32(),
                        source_id: 0,
                        start_byte: start,
                        end_byte: end,
                        relation,
                    });
                }
            }
            self.bodies.push(OracleBody {
                key,
                diagnostic_name: format!("body-{stable:016x}{local:016x}"),
                def_path: tcx.def_path_str(owner.to_def_id()),
                sites,
            });
        }
        Compilation::Continue
    }
}

/// A separate rustc callback, with independently constructed arguments and
/// no dependency on the driver's provisional inventory or encoded artifact.
fn oracle_compiler_bodies(source_path: &Path) -> (Vec<OracleBody>, ExitCode) {
    let scratch = tempfile::tempdir().expect("private oracle output");
    let source = fs::canonicalize(source_path).expect("oracle source path");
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
    let mut callback = OracleCallbacks {
        bodies: Vec::new(),
        source_path: source.clone(),
        source_len: fs::metadata(&source).expect("oracle source length").len(),
    };
    let exit = catch_with_exit_code(|| run_compiler(&argv, &mut callback));
    (callback.bodies, exit)
}

fn oracle_sha(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hash.finalize().into()
}

fn oracle_hex(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn oracle_frame(tag: u16, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&tag.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn oracle_stdlib_manifest(sysroot: &Path) -> [u8; 32] {
    let directory = sysroot.join("lib/rustlib/x86_64-unknown-linux-gnu/lib");
    let mut files = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        assert!(files.len() < 4096, "oracle file-count cap");
        files.push(entry.unwrap());
    }
    files.sort_unstable_by_key(|entry| entry.file_name());
    let mut hash = Sha256::new();
    hash.update(b"LCPGRF1/stdlib-files\0");
    let mut total_length = 0_u64;
    for entry in files {
        assert!(entry.file_type().unwrap().is_file());
        let name = entry.file_name();
        let name = name.as_bytes();
        let mut file = fs::File::open(entry.path()).unwrap();
        let length = file.metadata().unwrap().len();
        total_length = total_length
            .checked_add(length)
            .expect("bounded total length");
        assert!(length <= 512 * 1024 * 1024 && total_length <= 2 * 1024 * 1024 * 1024);
        let mut content = Sha256::new();
        let mut read_length = 0_u64;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            content.update(&buffer[..count]);
            read_length = read_length
                .checked_add(count as u64)
                .expect("bounded file read");
            assert!(read_length <= length);
        }
        assert_eq!(read_length, length);
        hash.update((name.len() as u32).to_le_bytes());
        hash.update(name);
        hash.update(length.to_le_bytes());
        hash.update(content.finalize());
    }
    hash.finalize().into()
}

fn expected(o: StructuralObservations) -> bool {
    o.full_compilation_success
        && o.identity_checked
        && o.within_caps
        && o.visited_bodies == o.body_count
        && o.ledger_count == o.body_count
        && o.eligible_sites == 0
}

fn compile(source: &[u8]) -> StructuralOutcome {
    let temporary = tempfile::tempdir().expect("private one-file fixture");
    let path = temporary.path().join("unit.rs");
    fs::write(&path, source).expect("write fixture");
    let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
        .expect("supported source");
    prepare_structural(snapshot).expect("typed structural outcome")
}

fn frames(bytes: &[u8]) -> Vec<(u16, &[u8])> {
    assert!(bytes.len() >= 96);
    let declared = u64::from_le_bytes(bytes[16..24].try_into().expect("payload length"));
    assert_eq!(declared as usize, bytes.len() - 96);
    let count = u32::from_le_bytes(bytes[24..28].try_into().expect("frame count"));
    let mut output = Vec::new();
    let mut at = 96usize;
    while at < bytes.len() {
        let tag = u16::from_le_bytes(bytes[at..at + 2].try_into().expect("tag"));
        let length = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("length"));
        let end = at + 8 + length as usize;
        assert!(end <= bytes.len());
        output.push((tag, &bytes[at..end]));
        at = end;
    }
    assert_eq!(output.len(), count as usize);
    output
}

#[test]
fn zero_eligible_full_compile_has_one_canonical_source_and_complete_body_ledgers() {
    let source = b"pub fn value() -> u32 { 7 }\n";
    let fixture = tempfile::tempdir().expect("private zero-site oracle fixture");
    let source_path = fixture.path().join("unit.rs");
    fs::write(&source_path, source).expect("write known-answer source");
    let (oracle_bodies, oracle_exit) = oracle_compiler_bodies(&source_path);
    assert_eq!(oracle_exit, ExitCode::SUCCESS);
    assert_eq!(oracle_bodies.len(), 1);
    assert_eq!(
        oracle_bodies[0].def_path.rsplit("::").next(),
        Some("value"),
        "independent rustc oracle must identify the fixture body: {oracle_bodies:?}"
    );
    let snapshot =
        SourceSnapshot::capture(&BuildSpec::one_file(source_path, PinnedCompiler::CURRENT))
            .expect("capture known-answer source");
    let candidate = match prepare_structural(snapshot).expect("typed structural result") {
        StructuralOutcome::Candidate(candidate) => candidate,
        StructuralOutcome::Incomplete { reason, bodies } => {
            panic!(
                "zero-eligible source incomplete: {reason:?}, bodies={}",
                bodies.len()
            )
        }
    };
    assert!(!candidate.bodies().is_empty());
    assert!(
        candidate
            .bodies()
            .iter()
            .all(|body| body.ledger.visited_eligible == 0)
    );
    assert!(
        candidate
            .bodies()
            .iter()
            .all(|body| body.ledger.emitted_rows == 0)
    );
    let label = candidate
        .prepared()
        .source()
        .canonical_path()
        .to_str()
        .expect("UTF-8 source path")
        .to_owned();
    let trusted = TrustedSource {
        path_label: label,
        bytes: source.to_vec(),
    };
    let artifact = decode(
        candidate.bytes(),
        std::slice::from_ref(&trusted),
        &Limits::local_test(),
    )
    .expect("one canonical wire codec validates candidate");
    assert_eq!(artifact.sources.len(), 1);
    assert_eq!(artifact.sites.len(), 0);
    assert_eq!(artifact.bodies.len(), artifact.ledgers.len());
    assert_eq!(artifact.bodies.len(), 1);
    assert!(
        artifact
            .ledgers
            .iter()
            .all(|ledger| ledger.visited_eligible == 0)
    );
    assert_eq!(
        artifact.inputs.iter().filter(|row| row.kind == 12).count(),
        1
    );
    let actual_frames = frames(candidate.bytes());
    let source_frame = actual_frames
        .iter()
        .find(|(tag, _)| *tag == 2)
        .expect("SOURCE frame")
        .1;
    let source_row = &artifact.sources[0];
    let source_digest = oracle_sha(&[source]);
    assert_eq!(candidate.prepared().source().sha256(), source_digest);
    assert_eq!(source_row.sha256, source_digest);
    assert_eq!(source_row.path_label, trusted.path_label);
    let mut expected_source_frame = Vec::new();
    expected_source_frame.extend_from_slice(&2_u16.to_le_bytes());
    expected_source_frame.extend_from_slice(&1_u16.to_le_bytes());
    expected_source_frame
        .extend_from_slice(&(49_u32 + trusted.path_label.len() as u32).to_le_bytes());
    expected_source_frame.extend_from_slice(&0_u32.to_le_bytes());
    expected_source_frame.extend_from_slice(&source_digest);
    expected_source_frame.extend_from_slice(&(source.len() as u64).to_le_bytes());
    expected_source_frame.push(1);
    expected_source_frame.extend_from_slice(&(trusted.path_label.len() as u32).to_le_bytes());
    expected_source_frame.extend_from_slice(trusted.path_label.as_bytes());
    assert_eq!(source_frame, expected_source_frame);
    let body_frame = actual_frames
        .iter()
        .find(|(tag, _)| *tag == 3)
        .expect("BODY frame")
        .1;
    let oracle_body = &oracle_bodies[0];
    let body = &candidate.bodies()[0].body;
    assert_eq!(&artifact.bodies[0], body);
    assert_eq!(body.opaque_def_path_hash, oracle_body.key);
    assert_eq!(body.diagnostic_name, oracle_body.diagnostic_name);
    let mut expected_body_frame = Vec::new();
    expected_body_frame.extend_from_slice(&3_u16.to_le_bytes());
    expected_body_frame.extend_from_slice(&1_u16.to_le_bytes());
    expected_body_frame
        .extend_from_slice(&(25_u32 + oracle_body.diagnostic_name.len() as u32).to_le_bytes());
    expected_body_frame.extend_from_slice(&0_u32.to_le_bytes());
    expected_body_frame.extend_from_slice(&oracle_body.key);
    expected_body_frame.push(1);
    expected_body_frame
        .extend_from_slice(&(oracle_body.diagnostic_name.len() as u32).to_le_bytes());
    expected_body_frame.extend_from_slice(oracle_body.diagnostic_name.as_bytes());
    assert_eq!(body_frame, expected_body_frame);
    let ledger = actual_frames
        .iter()
        .find(|(tag, _)| *tag == 5)
        .expect("LEDGER frame")
        .1;
    assert_eq!(ledger.len(), 40);
    assert_eq!(&ledger[8..16], &[0, 0, 0, 0, 1, 0, 1, 0]);
    assert!(ledger[16..].iter().all(|byte| *byte == 0));
    let commit = actual_frames.last().expect("COMMIT last");
    assert_eq!(commit.0, 6);
    assert_eq!(commit.1.len(), 136);
    let counts: Vec<u64> = commit.1[80..136]
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| u64::from_le_bytes(*chunk))
        .collect();
    assert_eq!(counts, vec![artifact.inputs.len() as u64, 1, 1, 0, 1, 0, 0]);
    // This oracle deliberately does not call the wire encoder or copy its
    // decoded INPUT values. It derives each value from pinned/compiler or
    // process observations, assembles all frame bytes, then recomputes both
    // identity digests and the complete envelope.
    let prepared = candidate.prepared();
    assert_eq!(prepared.compiler(), PinnedCompiler::CURRENT);
    assert_eq!(prepared.target(), "x86_64-unknown-linux-gnu");
    assert!(prepared.explicit_cfg().is_empty());
    let argv = prepared.argv();
    assert_eq!(argv.len(), 14);
    assert_eq!(
        &argv[1..8],
        [
            "--crate-name",
            "libcpg_probe",
            "--crate-type",
            "lib",
            "--edition",
            "2024",
            "--sysroot"
        ]
    );
    let sysroot =
        Path::new("/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu");
    assert_eq!(argv[8], sysroot.to_str().unwrap());
    assert_eq!(
        &argv[9..12],
        ["--target", "x86_64-unknown-linux-gnu", "--emit"]
    );
    assert!(argv[12].starts_with("metadata=/var/tmp/libcpg-rustfacts-driver-"));
    let metadata_path = Path::new(argv[12].strip_prefix("metadata=").unwrap());
    assert!(!metadata_path.parent().unwrap().exists());
    assert_eq!(argv[13], source_row.path_label);
    const RUSTC_SHA: &str = "369640757edac99bfa1358946cfc2861be80ec39785416a46c06a990840facfb";
    const DRIVER_SHA: &str = "7e6f797b101d89f250df2743542411e2929d69e756b7a9f0796697ef6fffd6e9";
    const LLVM_SHA: &str = "6497dfd00ef05bf213c05913e4de73d9c6e688c4ad34dec791f6a8ddb90ec506";
    assert_eq!(prepared.rustc_binary_sha256(), RUSTC_SHA);
    assert_eq!(prepared.loaded_driver_sha256(), DRIVER_SHA);
    assert_eq!(prepared.loaded_llvm_sha256(), LLVM_SHA);
    let source_manifest = oracle_sha(&[b"LCPGRF1/source-manifest\0", &expected_source_frame]);
    let mut rustc_dev = Sha256::new();
    rustc_dev.update(b"LCPGRF1/rustc-dev-mapped\0");
    for digest in [RUSTC_SHA, DRIVER_SHA, LLVM_SHA] {
        rustc_dev.update(oracle_hex(digest));
    }
    let mut expected_inputs = vec![
        Input {
            kind: 1,
            ordinal: 0,
            value: vec![1],
        },
        Input {
            kind: 2,
            ordinal: 0,
            value: oracle_hex(PinnedCompiler::CURRENT.commit),
        },
        Input {
            kind: 3,
            ordinal: 0,
            value: b"rustc 1.100.0-nightly (2e2b193f8 2026-09-02)".to_vec(),
        },
        Input {
            kind: 4,
            ordinal: 0,
            value: oracle_hex(RUSTC_SHA),
        },
        Input {
            kind: 5,
            ordinal: 0,
            value: oracle_stdlib_manifest(sysroot).to_vec(),
        },
        Input {
            kind: 6,
            ordinal: 0,
            value: b"x86_64-unknown-linux-gnu".to_vec(),
        },
        Input {
            kind: 7,
            ordinal: 0,
            value: 2024_u16.to_le_bytes().to_vec(),
        },
        Input {
            kind: 8,
            ordinal: 0,
            value: b"libcpg_probe".to_vec(),
        },
        Input {
            kind: 9,
            ordinal: 0,
            value: vec![1],
        },
    ];
    for (ordinal, arg) in argv.iter().enumerate() {
        expected_inputs.push(Input {
            kind: 10,
            ordinal: ordinal as u32,
            value: arg.as_bytes().to_vec(),
        });
    }
    let mut environment = Vec::new();
    for entry in std::env::vars_os() {
        assert!(environment.len() < 32, "oracle environment-entry cap");
        environment.push(entry);
    }
    environment.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    for (ordinal, (name, value)) in environment.iter().enumerate() {
        let name = name.to_str().expect("allow-listed UTF-8 environment name");
        assert!(
            value.as_bytes().len() <= 4096,
            "oracle environment-value cap"
        );
        let mut encoded = Vec::new();
        encoded.extend_from_slice(&(name.len() as u16).to_le_bytes());
        encoded.extend_from_slice(name.as_bytes());
        encoded.extend_from_slice(&(value.as_bytes().len() as u32).to_le_bytes());
        encoded.extend_from_slice(value.as_bytes());
        expected_inputs.push(Input {
            kind: 11,
            ordinal: ordinal as u32,
            value: encoded,
        });
    }
    expected_inputs.extend([
        Input {
            kind: 12,
            ordinal: 0,
            value: source_manifest.to_vec(),
        },
        Input {
            kind: 13,
            ordinal: 0,
            value: b"23.1.1".to_vec(),
        },
        Input {
            kind: 14,
            ordinal: 0,
            value: rustc_dev.finalize().to_vec(),
        },
    ]);
    expected_inputs.sort_unstable_by(|a, b| {
        (a.kind, a.ordinal, a.value.as_slice()).cmp(&(b.kind, b.ordinal, b.value.as_slice()))
    });
    assert_eq!(artifact.inputs, expected_inputs);
    let mut expected_input_frames = Vec::new();
    for row in &expected_inputs {
        let mut body = Vec::new();
        body.extend_from_slice(&row.kind.to_le_bytes());
        body.extend_from_slice(&row.ordinal.to_le_bytes());
        body.extend_from_slice(&(row.value.len() as u32).to_le_bytes());
        body.extend_from_slice(&row.value);
        expected_input_frames.extend_from_slice(&oracle_frame(1, &body));
    }
    let actual_inputs: Vec<_> = actual_frames
        .iter()
        .filter(|(tag, _)| *tag == 1)
        .map(|(_, row)| *row)
        .collect();
    let expected_input_rows: Vec<_> = frames(&{
        let mut envelope = vec![0_u8; 96];
        envelope[16..24].copy_from_slice(&(expected_input_frames.len() as u64).to_le_bytes());
        envelope[24..28].copy_from_slice(&(expected_inputs.len() as u32).to_le_bytes());
        envelope.extend_from_slice(&expected_input_frames);
        envelope
    })
    .into_iter()
    .map(|(_, row)| row.to_vec())
    .collect();
    assert_eq!(
        actual_inputs,
        expected_input_rows
            .iter()
            .map(Vec::as_slice)
            .collect::<Vec<_>>()
    );
    let unit_identity = oracle_sha(&[
        b"LCPGRF1/unit-identity\0",
        &expected_input_frames,
        &expected_source_frame,
    ]);
    let mut expected_ledger_payload = Vec::new();
    expected_ledger_payload.extend_from_slice(&0_u32.to_le_bytes());
    expected_ledger_payload.extend_from_slice(&1_u16.to_le_bytes());
    expected_ledger_payload.extend_from_slice(&1_u16.to_le_bytes());
    expected_ledger_payload.extend_from_slice(&0_u64.to_le_bytes());
    expected_ledger_payload.extend_from_slice(&0_u64.to_le_bytes());
    expected_ledger_payload.extend_from_slice(&0_u64.to_le_bytes());
    let expected_ledger_frame = oracle_frame(5, &expected_ledger_payload);
    assert_eq!(ledger, &expected_ledger_frame);
    let mut expected_commit_payload = Vec::new();
    expected_commit_payload.extend_from_slice(&unit_identity);
    expected_commit_payload.extend_from_slice(&source_manifest);
    expected_commit_payload.extend_from_slice(&0_u32.to_le_bytes());
    expected_commit_payload.extend_from_slice(&1_u16.to_le_bytes());
    expected_commit_payload.extend_from_slice(&1_u16.to_le_bytes());
    for count in [expected_inputs.len() as u64, 1, 1, 0, 1, 0, 0] {
        expected_commit_payload.extend_from_slice(&count.to_le_bytes());
    }
    assert_eq!(expected_commit_payload.len(), 128);
    let expected_commit_frame = oracle_frame(6, &expected_commit_payload);
    assert_eq!(commit.1, &expected_commit_frame);
    let mut expected_payload = expected_input_frames;
    expected_payload.extend_from_slice(&expected_source_frame);
    expected_payload.extend_from_slice(&expected_body_frame);
    expected_payload.extend_from_slice(&expected_ledger_frame);
    expected_payload.extend_from_slice(&expected_commit_frame);
    let mut expected_artifact = Vec::new();
    expected_artifact.extend_from_slice(b"LCPGRF1\0");
    expected_artifact.extend_from_slice(&1_u16.to_le_bytes());
    expected_artifact.extend_from_slice(&0_u16.to_le_bytes());
    expected_artifact.extend_from_slice(&96_u32.to_le_bytes());
    expected_artifact.extend_from_slice(&(expected_payload.len() as u64).to_le_bytes());
    expected_artifact.extend_from_slice(&((expected_inputs.len() + 4) as u32).to_le_bytes());
    expected_artifact.extend_from_slice(&0_u32.to_le_bytes());
    expected_artifact.extend_from_slice(&oracle_sha(&[&expected_payload]));
    expected_artifact.extend_from_slice(&unit_identity);
    expected_artifact.extend_from_slice(&expected_payload);
    assert_eq!(candidate.bytes(), expected_artifact);
    let mut wrong_source = trusted.clone();
    wrong_source.bytes[0] ^= 1;
    assert!(decode(candidate.bytes(), &[wrong_source], &Limits::local_test()).is_err());
    for kind in [4_u16, 6, 10] {
        let mut changed = artifact.clone();
        let value = &mut changed
            .inputs
            .iter_mut()
            .find(|row| row.kind == kind)
            .unwrap()
            .value;
        value[0] ^= 1;
        let variant = encode(
            &changed,
            std::slice::from_ref(&trusted),
            &Limits::local_test(),
        )
        .unwrap();
        assert_ne!(variant, candidate.bytes(), "changed input kind {kind}");
        assert!(
            decode(
                &variant,
                std::slice::from_ref(&trusted),
                &Limits::local_test()
            )
            .is_ok()
        );
    }
    let mut changed_edition = artifact;
    changed_edition
        .inputs
        .iter_mut()
        .find(|row| row.kind == 7)
        .expect("edition INPUT")
        .value[0] ^= 1;
    assert!(
        encode(
            &changed_edition,
            std::slice::from_ref(&trusted),
            &Limits::local_test()
        )
        .is_err(),
        "unsupported edition/config cannot be represented as Complete"
    );
}

#[test]
fn reordering_actual_compiler_body_and_input_rows_preserves_canonical_bytes() {
    let source = b"pub fn a() -> u32 { 1 } pub fn b() -> u32 { 2 }\n";
    let StructuralOutcome::Candidate(candidate) = compile(source) else {
        panic!("two zero-eligible bodies must form a candidate")
    };
    let label = candidate
        .prepared()
        .source()
        .canonical_path()
        .to_str()
        .unwrap()
        .to_owned();
    let trusted = TrustedSource {
        path_label: label,
        bytes: source.to_vec(),
    };
    let mut artifact = decode(
        candidate.bytes(),
        std::slice::from_ref(&trusted),
        &Limits::local_test(),
    )
    .unwrap();
    assert_eq!(artifact.bodies.len(), 2);
    artifact.inputs.reverse();
    artifact.bodies.reverse();
    artifact.ledgers.reverse();
    let replay = encode(&artifact, &[trusted], &Limits::local_test()).unwrap();
    assert_eq!(replay, candidate.bytes());
}

#[test]
fn copy_and_move_sites_form_exact_canonical_first_site_rows() {
    for (source, expected_relation) in [
        (b"pub fn copy(x: u32) -> u32 { let y = x; y }\n".as_slice(), 1),
        (b"pub struct NotCopy(pub String); pub fn move_once(x: NotCopy) -> NotCopy { let y = x; y }\n".as_slice(), 2),
    ] {
        let fixture = tempfile::tempdir().expect("private first-site oracle fixture");
        let source_path = fixture.path().join("unit.rs");
        fs::write(&source_path, source).expect("write first-site fixture");
        let (oracle_bodies, oracle_exit) = oracle_compiler_bodies(&source_path);
        assert_eq!(oracle_exit, ExitCode::SUCCESS);
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(
            source_path,
            PinnedCompiler::CURRENT,
        )).expect("capture first-site fixture");
        let StructuralOutcome::Candidate(candidate) =
            prepare_structural(snapshot).expect("typed first-site outcome") else {
            panic!("supported Copy/Move source must form a first-site candidate")
        };
        let bodies = candidate.bodies();
        assert!(bodies.iter().any(|body| body.ledger.visited_eligible > 0));
        assert!(bodies.iter().flat_map(|body| &body.uses).any(|site| site.eligible));
        let trusted = TrustedSource {
            path_label: candidate.prepared().source().canonical_path().to_str().unwrap().to_owned(),
            bytes: source.to_vec(),
        };
        let artifact = decode(candidate.bytes(), std::slice::from_ref(&trusted), &Limits::local_test()).unwrap();
        assert!(artifact.sites.iter().any(|site| site.relation == expected_relation));
        assert_eq!(oracle_bodies.len(), artifact.bodies.len());
        let mut oracle_sites = Vec::new();
        for body in oracle_bodies {
            let body_id = artifact.bodies.iter().position(|row|
                row.opaque_def_path_hash == body.key).expect("oracle body key") as u32;
            for mut site in body.sites {
                site.body_id = body_id;
                oracle_sites.push(site);
            }
        }
        oracle_sites.sort_unstable_by_key(|site| (
            site.body_id, site.basic_block, site.statement_index,
            site.operand_index, site.local_id, site.source_id,
            site.start_byte, site.end_byte, site.relation,
        ));
        assert_eq!(artifact.sites, oracle_sites, "independent pinned-MIR site oracle");
        assert_eq!(artifact.sites.len() as u64,
            bodies.iter().map(|body| body.ledger.visited_eligible).sum::<u64>());
        assert_eq!(encode(&artifact, &[trusted], &Limits::local_test()).unwrap(), candidate.bytes());
        for site in bodies.iter().flat_map(|body| &body.uses).filter(|site| site.eligible) {
            let (start, end) = site.source_range.expect("eligible source range");
            assert!(start <= end && end <= source.len() as u64);
            assert!(site.relation.is_some());
            assert!(site.local_id.is_some());
        }
    }
}

#[test]
fn projected_place_is_counted_as_excluded_and_never_emitted() {
    let source = b"pub struct Pair(pub String); pub fn projected(p: Pair) -> String { p.0 }\n";
    let StructuralOutcome::Candidate(candidate) = compile(source) else {
        panic!(
            "supported compilation with excluded projection must remain complete for the direct-site domain"
        )
    };
    let trusted = TrustedSource {
        path_label: candidate
            .prepared()
            .source()
            .canonical_path()
            .to_str()
            .unwrap()
            .to_owned(),
        bytes: source.to_vec(),
    };
    let artifact = decode(candidate.bytes(), &[trusted], &Limits::local_test()).unwrap();
    let mut excluded = 0u64;
    for body in candidate.bodies() {
        let canonical_body = artifact
            .bodies
            .iter()
            .position(|row| row.opaque_def_path_hash == body.body.opaque_def_path_hash)
            .expect("canonical body ID") as u32;
        for use_site in body.uses.iter().filter(|site| !site.eligible) {
            excluded += 1;
            assert!(
                artifact
                    .sites
                    .iter()
                    .all(|site| !(site.body_id == canonical_body
                        && site.basic_block == use_site.basic_block
                        && site.statement_index == use_site.statement_index)),
                "excluded projection cannot be promoted to a SITE row"
            );
        }
    }
    assert!(excluded > 0, "fixture must exercise a projected use");
    assert_eq!(
        excluded,
        artifact
            .ledgers
            .iter()
            .map(|row| row.excluded_scanned_use_sites)
            .sum::<u64>()
    );
}

#[test]
fn failed_compilation_after_provisional_scan_never_forms_candidate() {
    let source = b"pub struct NotCopy(pub String); pub fn invalid(x: NotCopy) { let y = x; let z = x; drop((y, z)); }\n";
    let fixture = tempfile::tempdir().expect("private failed-compiler oracle fixture");
    let source_path = fixture.path().join("unit.rs");
    fs::write(&source_path, source).unwrap();
    let (provisional_bodies, terminal_exit) = oracle_compiler_bodies(&source_path);
    assert_ne!(terminal_exit, ExitCode::SUCCESS);
    assert!(
        provisional_bodies
            .iter()
            .any(|body| body.def_path.rsplit("::").next() == Some("invalid")),
        "rustc must expose the body to an after-expansion callback before E0382: {provisional_bodies:?}"
    );
    assert!(matches!(
        compile(source),
        StructuralOutcome::Incomplete {
            reason: IncompleteReason::CompilerFailed,
            ..
        }
    ));
}

#[test]
fn finite_gate_cross_product_matches_formal_predicate() {
    // Small-state exhaustive counterpart to the TLC BodyCount=3 search.
    for body_count in 0..=4 {
        for visited_bodies in 0..=5 {
            for ledger_count in 0..=5 {
                for eligible_sites in 0..=2 {
                    for mask in 0_u8..8 {
                        let o = StructuralObservations {
                            body_count,
                            visited_bodies,
                            ledger_count,
                            eligible_sites,
                            full_compilation_success: mask & 1 != 0,
                            identity_checked: mask & 2 != 0,
                            within_caps: mask & 4 != 0,
                        };
                        assert_eq!(structural_candidate(o), expected(o));
                    }
                }
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Rocq complete_candidate_sound and complete_candidate_complete.
    #[test]
    fn complete_iff_all_terminal_zero_coverage_gates_hold(
        body_count in 0_usize..=4096,
        visited_bodies in 0_usize..=4097,
        ledger_count in 0_usize..=4097,
        eligible_sites in 0_u64..=16384,
        full_compilation_success in any::<bool>(),
        identity_checked in any::<bool>(),
        within_caps in any::<bool>(),
    ) {
        let o = StructuralObservations {
            body_count, visited_bodies, ledger_count, eligible_sites,
            full_compilation_success, identity_checked, within_caps,
        };
        let got = structural_candidate(o);
        prop_assert_eq!(got, expected(o));
        if got {
            prop_assert!(full_compilation_success && identity_checked && within_caps);
            prop_assert_eq!(visited_bodies, body_count);
            prop_assert_eq!(ledger_count, body_count);
            prop_assert_eq!(eligible_sites, 0);
        }
    }

    // Rocq eligible_site_forbids_empty_complete / failed_compiler_forbids_complete.
    #[test]
    fn any_unemitted_eligible_or_failed_compilation_is_incomplete(
        body_count in 0_usize..=4096,
        eligible_sites in 1_u64..=16384,
    ) {
        let ready = StructuralObservations {
            body_count,
            visited_bodies: body_count,
            ledger_count: body_count,
            eligible_sites,
            full_compilation_success: true,
            identity_checked: true,
            within_caps: true,
        };
        prop_assert!(!structural_candidate(ready));
        let failed = StructuralObservations {
            eligible_sites: 0,
            full_compilation_success: false,
            ..ready
        };
        prop_assert!(!structural_candidate(failed));
    }
}
