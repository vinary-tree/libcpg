//! One-file, in-service worker supervision and atomic terminal publication.
//! The wire crate remains the only serializer of compiler fact rows. This
//! module adds a fixed producer receipt and an atomic visibility boundary.

use super::{BuildSpec, DriverError, PinnedCompiler, SourceSnapshot, prepare_structural};
use crate::{IncompleteReason, StructuralOutcome};
use libcpg_rust_fact_wire::{Limits, TrustedSource, decode, encode};
use sha2::{Digest, Sha256};
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const MAX_WIRE: usize = 4 * 1024 * 1024;
const WORKER_HEADER: usize = 5;
const RECEIPT_HEADER: usize = 144;
const RECEIPT_MAGIC: &[u8; 8] = b"LCPGRP1\0";
const MAX_TIMEOUT: Duration = Duration::from_secs(300);
const STAGE_PREFIX: &str = ".libcpg-rf-stage-";
const FINAL_SUFFIX: &str = ".complete";
const MAX_OUTPUT_ENTRIES: usize = 128;
const MIN_FREE_DISK: u64 = 16 * 1024 * 1024;

/// The pure seven-part gate checked by Rocq and TLC. Supplying these bits is
/// not producer authority: the public supervisor constructs them internally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicationObservation {
    pub full_compile: bool,
    pub wire_valid: bool,
    pub source_equal: bool,
    pub within_caps: bool,
    pub child_reaped: bool,
    pub not_cancelled: bool,
    pub stage_synced: bool,
}

#[must_use]
pub fn may_publish(o: PublicationObservation) -> bool {
    o.full_compile
        && o.wire_valid
        && o.source_equal
        && o.within_caps
        && o.child_reaped
        && o.not_cancelled
        && o.stage_synced
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublicationReason {
    UnsupportedProfile,
    InvalidSource(DriverError),
    InvalidOutput,
    DiskLimit,
    Busy,
    SpawnFailure,
    Cancelled,
    Timeout,
    AbnormalExit(i32),
    WorkerFailure,
    CompilerFailed,
    EligibleSites,
    UnsupportedIdentity,
    OutputLimit,
    MalformedOutput,
    SourceMismatch,
    WireInvalid,
    StageFailure,
    Collision,
}

#[derive(Clone, Debug)]
pub struct PublishedArtifact {
    path: PathBuf,
    unit_identity: [u8; 32],
    wire_sha256: [u8; 32],
}

impl PublishedArtifact {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
    #[must_use]
    pub fn unit_identity(&self) -> [u8; 32] {
        self.unit_identity
    }
    #[must_use]
    pub fn wire_sha256(&self) -> [u8; 32] {
        self.wire_sha256
    }
}

#[derive(Clone, Debug)]
pub enum PublicationOutcome {
    Complete(PublishedArtifact),
    Incomplete(PublicationReason),
    /// Rename succeeded, but an after-rename durability check failed. The
    /// final path can be visible; calling this Incomplete would be unsound.
    DurabilityUnknown(PublishedArtifact),
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hash_file(path: &Path, cap: u64) -> Result<[u8; 32], PublicationReason> {
    let mut file = File::open(path).map_err(|_| PublicationReason::UnsupportedProfile)?;
    let length = file
        .metadata()
        .map_err(|_| PublicationReason::UnsupportedProfile)?
        .len();
    if length > cap {
        return Err(PublicationReason::OutputLimit);
    }
    let mut hash = Sha256::new();
    let mut read_total = 0_u64;
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| PublicationReason::UnsupportedProfile)?;
        if count == 0 {
            break;
        }
        read_total = read_total
            .checked_add(count as u64)
            .ok_or(PublicationReason::OutputLimit)?;
        if read_total > cap {
            return Err(PublicationReason::OutputLimit);
        }
        hash.update(&buffer[..count]);
    }
    if read_total != length {
        return Err(PublicationReason::UnsupportedProfile);
    }
    Ok(hash.finalize().into())
}

fn service_profile_present() -> bool {
    let Ok(cgroup) = fs::read_to_string("/proc/self/cgroup") else {
        return false;
    };
    cgroup.lines().any(|line| {
        line.split('/').any(|component| {
            component.starts_with("libcpg-rustfacts-profile-") && component.ends_with(".service")
        })
    })
}

fn disk_free(path: &Path) -> Result<u64, PublicationReason> {
    let name =
        CString::new(path.as_os_str().as_bytes()).map_err(|_| PublicationReason::InvalidOutput)?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: name is NUL terminated and stats points to writable storage.
    if unsafe { libc::statvfs(name.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return Err(PublicationReason::DiskLimit);
    }
    // SAFETY: statvfs returned success and initialized the entire structure.
    let stats = unsafe { stats.assume_init() };
    stats
        .f_bavail
        .checked_mul(stats.f_frsize)
        .ok_or(PublicationReason::DiskLimit)
}

fn admit_free_disk(bytes: u64) -> Result<(), PublicationReason> {
    if bytes < MIN_FREE_DISK {
        Err(PublicationReason::DiskLimit)
    } else {
        Ok(())
    }
}

fn private_output_dir(path: &Path) -> Result<PathBuf, PublicationReason> {
    let metadata = fs::symlink_metadata(path).map_err(|_| PublicationReason::InvalidOutput)?;
    if !metadata.file_type().is_dir() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(PublicationReason::InvalidOutput);
    }
    // A private directory is task-owned; the supervisor never creates an
    // arbitrary caller path or follows a symlinked directory.
    if metadata.uid() != unsafe { libc::geteuid() } {
        return Err(PublicationReason::InvalidOutput);
    }
    let canonical = fs::canonicalize(path).map_err(|_| PublicationReason::InvalidOutput)?;
    admit_free_disk(disk_free(&canonical)?)?;
    Ok(canonical)
}

fn lock_and_clean(directory: &Path) -> Result<File, PublicationReason> {
    let lock_path = directory.join(".libcpg-rf.lock");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(lock_path)
        .map_err(|_| PublicationReason::InvalidOutput)?;
    let lock_metadata = lock
        .metadata()
        .map_err(|_| PublicationReason::InvalidOutput)?;
    if !lock_metadata.file_type().is_file()
        || lock_metadata.uid() != unsafe { libc::geteuid() }
        || lock_metadata.permissions().mode() & 0o077 != 0
    {
        return Err(PublicationReason::InvalidOutput);
    }
    // SAFETY: fd is a live owned file descriptor and flock needs no pointers.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(PublicationReason::Busy);
    }
    let mut scanned = 0usize;
    let mut retained = 0usize;
    for entry in fs::read_dir(directory).map_err(|_| PublicationReason::InvalidOutput)? {
        scanned = scanned
            .checked_add(1)
            .ok_or(PublicationReason::OutputLimit)?;
        if scanned > MAX_OUTPUT_ENTRIES {
            return Err(PublicationReason::OutputLimit);
        }
        let entry = entry.map_err(|_| PublicationReason::InvalidOutput)?;
        if entry
            .file_name()
            .as_bytes()
            .starts_with(STAGE_PREFIX.as_bytes())
        {
            if !entry
                .file_type()
                .map_err(|_| PublicationReason::InvalidOutput)?
                .is_file()
            {
                return Err(PublicationReason::InvalidOutput);
            }
            fs::remove_file(entry.path()).map_err(|_| PublicationReason::InvalidOutput)?;
        } else {
            retained = retained
                .checked_add(1)
                .ok_or(PublicationReason::OutputLimit)?;
        }
    }
    // Reserve one directory entry for a staged file. A crash with that stage
    // must still leave the next launch inside the bounded cleanup scan.
    if retained >= MAX_OUTPUT_ENTRIES {
        return Err(PublicationReason::OutputLimit);
    }
    Ok(lock)
}

fn read_worker_output(mut stdout: impl Read) -> Result<Vec<u8>, PublicationReason> {
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8 * 1024];
    loop {
        let count = stdout
            .read(&mut buffer)
            .map_err(|_| PublicationReason::MalformedOutput)?;
        if count == 0 {
            break;
        }
        if output
            .len()
            .checked_add(count)
            .is_none_or(|n| n > MAX_WIRE + WORKER_HEADER)
        {
            return Err(PublicationReason::OutputLimit);
        }
        output.extend_from_slice(&buffer[..count]);
    }
    Ok(output)
}

fn kill_group(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: the worker was spawned in its own process group; a negative
        // pid targets that group, including descendants that inherited stdout.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

fn stop_group_and_reap(child: &mut Child) {
    kill_group(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

fn supervise_worker(
    executable: &Path,
    source_path: &Path,
    cancelled: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>, PublicationReason> {
    let mut child = Command::new(executable)
        .arg("--worker")
        .arg(source_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .process_group(0)
        .spawn()
        .map_err(|_| PublicationReason::SpawnFailure)?;
    let Some(stdout) = child.stdout.take() else {
        stop_group_and_reap(&mut child);
        return Err(PublicationReason::SpawnFailure);
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let reader = thread::Builder::new()
        .name("libcpg-rf-output".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let _ = tx.send(read_worker_output(stdout));
        });
    let reader = match reader {
        Ok(reader) => reader,
        Err(_) => {
            stop_group_and_reap(&mut child);
            return Err(PublicationReason::SpawnFailure);
        }
    };
    let deadline = Instant::now() + timeout;
    let mut output = None;
    loop {
        if cancelled.load(Ordering::SeqCst) {
            stop_group_and_reap(&mut child);
            let _ = reader.join();
            return Err(PublicationReason::Cancelled);
        }
        if Instant::now() >= deadline {
            stop_group_and_reap(&mut child);
            let _ = reader.join();
            return Err(PublicationReason::Timeout);
        }
        if output.is_none() {
            match rx.try_recv() {
                Ok(Ok(bytes)) => output = Some(bytes),
                Ok(Err(reason)) => {
                    stop_group_and_reap(&mut child);
                    let _ = reader.join();
                    return Err(reason);
                }
                Err(TryRecvError::Disconnected) => {
                    stop_group_and_reap(&mut child);
                    let _ = reader.join();
                    return Err(PublicationReason::MalformedOutput);
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(signal) = status.signal() {
                    kill_group(child.id());
                    let _ = reader.join();
                    return Err(PublicationReason::AbnormalExit(signal));
                }
                if !status.success() {
                    kill_group(child.id());
                    let _ = reader.join();
                    return Err(PublicationReason::WorkerFailure);
                }
                let received = match output {
                    Some(bytes) => bytes,
                    None => match rx.recv_timeout(Duration::from_secs(2)) {
                        Ok(Ok(bytes)) => bytes,
                        Ok(Err(reason)) => {
                            kill_group(child.id());
                            let _ = reader.join();
                            return Err(reason);
                        }
                        Err(_) => {
                            kill_group(child.id());
                            let _ = reader.join();
                            return Err(PublicationReason::MalformedOutput);
                        }
                    },
                };
                if reader.join().is_err() {
                    return Err(PublicationReason::WorkerFailure);
                }
                return Ok(received);
            }
            Ok(None) => thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                stop_group_and_reap(&mut child);
                let _ = reader.join();
                return Err(PublicationReason::WorkerFailure);
            }
        }
    }
}

fn parse_worker(bytes: &[u8]) -> Result<&[u8], PublicationReason> {
    let header = bytes
        .get(..WORKER_HEADER)
        .ok_or(PublicationReason::MalformedOutput)?;
    let length = u32::from_le_bytes(header[1..5].try_into().unwrap()) as usize;
    if bytes.len() != WORKER_HEADER + length || length > MAX_WIRE {
        return Err(PublicationReason::MalformedOutput);
    }
    match header[0] {
        1 if length >= 96 => Ok(&bytes[WORKER_HEADER..]),
        2 if length == 1 => Err(match bytes[WORKER_HEADER] {
            1 => PublicationReason::CompilerFailed,
            2 => PublicationReason::EligibleSites,
            3 => PublicationReason::UnsupportedIdentity,
            _ => PublicationReason::MalformedOutput,
        }),
        _ => Err(PublicationReason::MalformedOutput),
    }
}

fn record(
    wire: &[u8],
    source: &[u8],
    worker_digest: [u8; 32],
) -> Result<Vec<u8>, PublicationReason> {
    if wire.len() < 96 || wire.len() > MAX_WIRE {
        return Err(PublicationReason::WireInvalid);
    }
    let unit_identity: [u8; 32] = wire[64..96].try_into().unwrap();
    let mut result = Vec::new();
    result
        .try_reserve_exact(RECEIPT_HEADER + wire.len())
        .map_err(|_| PublicationReason::OutputLimit)?;
    result.extend_from_slice(RECEIPT_MAGIC);
    result.extend_from_slice(&1_u16.to_le_bytes());
    result.extend_from_slice(&(RECEIPT_HEADER as u16).to_le_bytes());
    result.extend_from_slice(&(wire.len() as u32).to_le_bytes());
    result.extend_from_slice(&worker_digest);
    result.extend_from_slice(&sha256(source));
    result.extend_from_slice(&sha256(wire));
    result.extend_from_slice(&unit_identity);
    result.extend_from_slice(wire);
    debug_assert_eq!(result.len(), RECEIPT_HEADER + wire.len());
    Ok(result)
}

fn check_canonical_zero_wire(
    wire: &[u8],
    trusted: &TrustedSource,
) -> Result<(), PublicationReason> {
    let artifact = decode(wire, std::slice::from_ref(trusted), &Limits::local_test())
        .map_err(|_| PublicationReason::SourceMismatch)?;
    let canonical = encode(
        &artifact,
        std::slice::from_ref(trusted),
        &Limits::local_test(),
    )
    .map_err(|_| PublicationReason::WireInvalid)?;
    if canonical != wire || !artifact.sites.is_empty() || artifact.sources.len() != 1 {
        return Err(PublicationReason::WireInvalid);
    }
    Ok(())
}

/// Validate a published receipt and its canonical fact artifact against
/// independently supplied owned source bytes and the expected worker binary.
/// This is an integrity check, not a substitute for a trusted producer path.
pub fn verify_published(
    path: &Path,
    trusted: &TrustedSource,
    expected_worker_sha256: [u8; 32],
) -> Result<PublishedArtifact, PublicationReason> {
    let metadata = fs::symlink_metadata(path).map_err(|_| PublicationReason::WireInvalid)?;
    if !metadata.file_type().is_file()
        || metadata.len() < (RECEIPT_HEADER + 96) as u64
        || metadata.len() > (RECEIPT_HEADER + MAX_WIRE) as u64
    {
        return Err(PublicationReason::WireInvalid);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| PublicationReason::WireInvalid)?
        .take((RECEIPT_HEADER + MAX_WIRE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| PublicationReason::WireInvalid)?;
    if bytes.len() != metadata.len() as usize
        || bytes.get(..8) != Some(RECEIPT_MAGIC.as_slice())
        || bytes.get(8..10) != Some(&1_u16.to_le_bytes())
        || bytes.get(10..12) != Some(&(RECEIPT_HEADER as u16).to_le_bytes())
    {
        return Err(PublicationReason::WireInvalid);
    }
    let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    if length != bytes.len() - RECEIPT_HEADER {
        return Err(PublicationReason::WireInvalid);
    }
    let wire = &bytes[RECEIPT_HEADER..];
    let wire_sha256 = sha256(wire);
    let unit_identity: [u8; 32] = wire[64..96].try_into().unwrap();
    if bytes[16..48] != expected_worker_sha256
        || bytes[48..80] != sha256(&trusted.bytes)
        || bytes[80..112] != wire_sha256
        || bytes[112..144] != unit_identity
        || path.file_name().and_then(|name| name.to_str())
            != Some(format!("{}{}", hex_digest(&unit_identity), FINAL_SUFFIX).as_str())
    {
        return Err(PublicationReason::WireInvalid);
    }
    check_canonical_zero_wire(wire, trusted).map_err(|_| PublicationReason::WireInvalid)?;
    Ok(PublishedArtifact {
        path: path.to_path_buf(),
        unit_identity,
        wire_sha256,
    })
}

fn hex_digest(bytes: &[u8; 32]) -> String {
    let mut output = String::with_capacity(64);
    for byte in bytes {
        use std::fmt::Write as _;
        write!(output, "{byte:02x}").expect("String writes cannot fail");
    }
    output
}

fn atomic_noreplace(stage: &Path, final_path: &Path) -> io::Result<()> {
    let old = CString::new(stage.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let new = CString::new(final_path.as_os_str().as_bytes())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: both path strings are NUL-terminated and live for the call.
    // RENAME_NOREPLACE is the single visibility linearization point. Unlike
    // tempfile's portable fallback, no link-then-unlink path is permitted.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            old.as_ptr(),
            libc::AT_FDCWD,
            new.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn publish_record(
    directory: &Path,
    record: &[u8],
    cancelled: &AtomicBool,
) -> Result<PublicationOutcome, PublicationReason> {
    let unit_identity: [u8; 32] = record[112..144].try_into().unwrap();
    let wire_sha256: [u8; 32] = record[80..112].try_into().unwrap();
    let final_path = directory.join(format!("{}{}", hex_digest(&unit_identity), FINAL_SUFFIX));
    let published = PublishedArtifact {
        path: final_path.clone(),
        unit_identity,
        wire_sha256,
    };
    let mut stage = tempfile::Builder::new()
        .prefix(STAGE_PREFIX)
        .suffix(".tmp")
        .tempfile_in(directory)
        .map_err(|_| PublicationReason::StageFailure)?;
    stage
        .write_all(record)
        .map_err(|_| PublicationReason::DiskLimit)?;
    stage
        .as_file()
        .sync_all()
        .map_err(|_| PublicationReason::StageFailure)?;
    let gates = PublicationObservation {
        full_compile: true,
        wire_valid: true,
        source_equal: true,
        within_caps: true,
        child_reaped: true,
        not_cancelled: !cancelled.load(Ordering::SeqCst),
        stage_synced: true,
    };
    if !may_publish(gates) {
        return Err(PublicationReason::Cancelled);
    }
    match atomic_noreplace(stage.path(), &final_path) {
        Ok(_) => {
            let directory_file =
                File::open(directory).map_err(|_| PublicationReason::StageFailure)?;
            if directory_file.sync_all().is_err() {
                return Ok(PublicationOutcome::DurabilityUnknown(published));
            }
            Ok(PublicationOutcome::Complete(published))
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let metadata =
                fs::symlink_metadata(&final_path).map_err(|_| PublicationReason::Collision)?;
            if !metadata.file_type().is_file() || metadata.len() != record.len() as u64 {
                return Err(PublicationReason::Collision);
            }
            let mut existing = Vec::new();
            File::open(&final_path)
                .map_err(|_| PublicationReason::Collision)?
                .take((record.len() + 1) as u64)
                .read_to_end(&mut existing)
                .map_err(|_| PublicationReason::Collision)?;
            if existing == record {
                Ok(PublicationOutcome::Complete(published))
            } else {
                Err(PublicationReason::Collision)
            }
        }
        Err(_) => Err(PublicationReason::StageFailure),
    }
}

/// The only public path to a Complete publication. It requires the verified
/// T3a1 service cgroup and a private existing output directory. The worker
/// is this same executable; callers cannot supply an alternative program.
pub fn supervise_publication(
    source_path: &Path,
    output_dir: &Path,
    cancelled: &AtomicBool,
    timeout: Duration,
) -> PublicationOutcome {
    let run = || -> Result<PublicationOutcome, PublicationReason> {
        if !service_profile_present() || timeout.is_zero() || timeout > MAX_TIMEOUT {
            return Err(PublicationReason::UnsupportedProfile);
        }
        let directory = private_output_dir(output_dir)?;
        let _lock = lock_and_clean(&directory)?;
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(
            source_path.to_path_buf(),
            PinnedCompiler::CURRENT,
        ))
        .map_err(PublicationReason::InvalidSource)?;
        let executable =
            std::env::current_exe().map_err(|_| PublicationReason::UnsupportedProfile)?;
        let executable_digest = hash_file(&executable, 512 * 1024 * 1024)?;
        let output = supervise_worker(&executable, snapshot.canonical_path(), cancelled, timeout)?;
        let wire = parse_worker(&output)?;
        let trusted = TrustedSource {
            path_label: snapshot
                .canonical_path()
                .to_str()
                .ok_or(PublicationReason::SourceMismatch)?
                .to_owned(),
            bytes: snapshot.bytes().to_vec(),
        };
        check_canonical_zero_wire(wire, &trusted)?;
        let record = record(wire, snapshot.bytes(), executable_digest)?;
        publish_record(&directory, &record, cancelled)
    };
    match run() {
        Ok(outcome) => outcome,
        Err(reason) => PublicationOutcome::Incomplete(reason),
    }
}

fn worker_frame(status: u8, payload: &[u8]) -> Result<Vec<u8>, PublicationReason> {
    if payload.len() > MAX_WIRE {
        return Err(PublicationReason::OutputLimit);
    }
    let mut frame = Vec::with_capacity(WORKER_HEADER + payload.len());
    frame.push(status);
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(payload);
    Ok(frame)
}

/// Binary-only fixed worker protocol. This emits provisional bytes, never a
/// Complete publication; the supervising path is the sole authority gate.
pub fn worker_main(source_path: &Path) -> i32 {
    if !service_profile_present() {
        return 2;
    }
    let result = SourceSnapshot::capture(&BuildSpec::one_file(
        source_path.to_path_buf(),
        PinnedCompiler::CURRENT,
    ))
    .and_then(prepare_structural);
    let frame = match result {
        Ok(StructuralOutcome::Candidate(candidate)) => worker_frame(1, candidate.bytes()),
        Ok(StructuralOutcome::Incomplete { reason, .. }) => {
            let code = match reason {
                IncompleteReason::CompilerFailed => 1,
                IncompleteReason::EligibleSites => 2,
                IncompleteReason::UnsupportedIdentity => 3,
            };
            worker_frame(2, &[code])
        }
        Err(_) => return 2,
    };
    let Ok(frame) = frame else {
        return 2;
    };
    if std::io::stdout().write_all(&frame).is_err() {
        return 2;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn all_128_formal_gate_combinations_match_conjunction() {
        for mask in 0_u8..128 {
            let o = PublicationObservation {
                full_compile: mask & 1 != 0,
                wire_valid: mask & 2 != 0,
                source_equal: mask & 4 != 0,
                within_caps: mask & 8 != 0,
                child_reaped: mask & 16 != 0,
                not_cancelled: mask & 32 != 0,
                stage_synced: mask & 64 != 0,
            };
            assert_eq!(may_publish(o), mask == 127);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]
        #[test]
        fn failed_or_cancelled_never_publishes(mask in any::<u8>()) {
            let o = PublicationObservation {
                full_compile: mask & 1 != 0,
                wire_valid: mask & 2 != 0,
                source_equal: mask & 4 != 0,
                within_caps: mask & 8 != 0,
                child_reaped: mask & 16 != 0,
                not_cancelled: mask & 32 != 0,
                stage_synced: mask & 64 != 0,
            };
            prop_assert_eq!(may_publish(o), mask & 127 == 127);
            if !o.full_compile || !o.not_cancelled {
                prop_assert!(!may_publish(o));
            }
        }
    }

    #[test]
    fn malformed_and_oversize_worker_frames_are_incomplete() {
        assert_eq!(parse_worker(&[]), Err(PublicationReason::MalformedOutput));
        assert_eq!(
            parse_worker(&[1, 0, 0, 0, 0]),
            Err(PublicationReason::MalformedOutput)
        );
        assert_eq!(
            parse_worker(&[2, 1, 0, 0, 0, 9]),
            Err(PublicationReason::MalformedOutput)
        );
        assert_eq!(
            parse_worker(&[1, 96, 0, 0, 0]),
            Err(PublicationReason::MalformedOutput)
        );
        assert_eq!(
            read_worker_output(std::io::repeat(1).take((MAX_WIRE + WORKER_HEADER + 1) as u64)),
            Err(PublicationReason::OutputLimit)
        );
    }

    #[test]
    fn bounded_reader_runs_on_a_64k_stack() {
        let reader = thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(|| read_worker_output(std::io::repeat(7).take(16 * 1024)))
            .unwrap();
        assert_eq!(reader.join().unwrap().unwrap().len(), 16 * 1024);
    }

    #[test]
    fn atomic_publication_is_idempotent_and_rejects_content_collisions() {
        let directory = tempfile::tempdir().unwrap();
        let cancelled = AtomicBool::new(false);
        // This is a filesystem-boundary test. Wire validity is tested by the
        // shared codec and by the actual fixed-binary integration fixture.
        let mut bytes = vec![0_u8; RECEIPT_HEADER + 96];
        bytes[112..144].fill(3);
        let first = publish_record(directory.path(), &bytes, &cancelled).unwrap();
        let PublicationOutcome::Complete(first) = first else {
            panic!("first no-replace rename did not commit");
        };
        let replay = publish_record(directory.path(), &bytes, &cancelled).unwrap();
        let PublicationOutcome::Complete(replay) = replay else {
            panic!("exact byte replay was not idempotent");
        };
        assert_eq!(first.path(), replay.path());
        assert_eq!(fs::read(first.path()).unwrap(), bytes);
        bytes[RECEIPT_HEADER] ^= 1;
        assert!(matches!(
            publish_record(directory.path(), &bytes, &cancelled),
            Err(PublicationReason::Collision)
        ));
        assert_ne!(fs::read(first.path()).unwrap(), bytes);
        assert!(fs::read_dir(directory.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .as_bytes()
                .starts_with(STAGE_PREFIX.as_bytes())
        }));
    }

    #[test]
    fn cancelled_stage_never_becomes_a_complete_name() {
        let directory = tempfile::tempdir().unwrap();
        let cancelled = AtomicBool::new(true);
        let bytes = vec![0_u8; RECEIPT_HEADER + 96];
        assert!(matches!(
            publish_record(directory.path(), &bytes, &cancelled),
            Err(PublicationReason::Cancelled)
        ));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn output_entry_cap_reserves_room_for_restart_cleanup() {
        let directory = tempfile::tempdir().unwrap();
        for i in 0..(MAX_OUTPUT_ENTRIES - 2) {
            fs::write(directory.path().join(format!("keep-{i}")), b"").unwrap();
        }
        drop(lock_and_clean(directory.path()).unwrap());
        let stale = directory.path().join(format!("{STAGE_PREFIX}stale.tmp"));
        fs::write(&stale, b"incomplete").unwrap();
        drop(lock_and_clean(directory.path()).unwrap());
        assert!(!stale.exists());
        fs::write(directory.path().join("limit"), b"").unwrap();
        assert!(matches!(
            lock_and_clean(directory.path()),
            Err(PublicationReason::OutputLimit)
        ));
    }

    #[test]
    fn disk_free_preflight_is_inclusive_at_the_declared_boundary() {
        assert_eq!(admit_free_disk(0), Err(PublicationReason::DiskLimit));
        assert_eq!(
            admit_free_disk(MIN_FREE_DISK - 1),
            Err(PublicationReason::DiskLimit)
        );
        assert_eq!(admit_free_disk(MIN_FREE_DISK), Ok(()));
        assert_eq!(admit_free_disk(u64::MAX), Ok(()));
    }

    #[test]
    fn partial_worker_stream_is_incomplete_and_timeout_kills_descendants() {
        let temporary = tempfile::tempdir().unwrap();
        let partial = temporary.path().join("partial-worker");
        fs::write(&partial, b"#!/bin/sh\nprintf '\\001\\140\\000\\000\\000'\n").unwrap();
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o700)).unwrap();
        let output = supervise_worker(
            &partial,
            temporary.path(),
            &AtomicBool::new(false),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(
            parse_worker(&output),
            Err(PublicationReason::MalformedOutput)
        );

        let sleeper = temporary.path().join("sleeper-worker");
        let pid_file = temporary.path().join("descendant.pid");
        fs::write(&sleeper, b"#!/bin/sh\nsleep 30 &\necho $! > \"$2\"\nwait\n").unwrap();
        fs::set_permissions(&sleeper, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(
            supervise_worker(
                &sleeper,
                &pid_file,
                &AtomicBool::new(false),
                Duration::from_millis(300),
            ),
            Err(PublicationReason::Timeout)
        ));
        let pid: u32 = fs::read_to_string(pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let state = fs::read_to_string(format!("/proc/{pid}/stat"));
            if state.as_ref().is_err()
                || state
                    .as_ref()
                    .ok()
                    .and_then(|line| line.split_once(") "))
                    .is_some_and(|(_, tail)| tail.starts_with('Z'))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "live descendant survived group kill"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
