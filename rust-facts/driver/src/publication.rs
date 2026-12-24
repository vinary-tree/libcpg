//! One-file, in-service worker supervision and atomic terminal publication.
//! The wire crate remains the only serializer of compiler fact rows. This
//! module adds a fixed producer receipt and an atomic visibility boundary.

use super::{
    BuildSpec, DriverError, PinnedCompiler, SourceSnapshot, prepare_control, prepare_structural,
    prepare_uses,
};
use crate::{IncompleteReason, StructuralOutcome};
use libcpg_rust_fact_wire::receipt::{
    Profile as ReceiptProfile, ReceiptError, check_receipt, encode_receipt, published_file_name,
};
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
use std::sync::atomic::{AtomicU8, Ordering};
use std::thread;
use std::time::{Duration, Instant};

const MAX_WIRE: usize = 4 * 1024 * 1024;
const WORKER_HEADER: usize = 5;
const RECEIPT_HEADER: usize = 144;
// The magic is owned by the wire crate; this copy is kept for the test that
// checks worker frames never begin with it.
#[cfg(test)]
const RECEIPT_MAGIC: &[u8; 8] = b"LCPGRP1\0";
const MAX_TIMEOUT: Duration = Duration::from_secs(300);
const STAGE_PREFIX: &str = ".libcpg-rf-stage-";
const FINAL_SUFFIX: &str = ".complete";
const CONTROL_FINAL_SUFFIX: &str = ".control.complete";
const USE_FINAL_SUFFIX: &str = ".use.complete";

#[derive(Clone, Copy)]
enum WireProfile {
    FirstSite,
    Control,
    Use,
}

impl WireProfile {
    fn suffix(self) -> &'static str {
        match self {
            Self::FirstSite => FINAL_SUFFIX,
            Self::Control => CONTROL_FINAL_SUFFIX,
            Self::Use => USE_FINAL_SUFFIX,
        }
    }

    fn receipt_profile(self) -> ReceiptProfile {
        match self {
            Self::FirstSite => ReceiptProfile::FirstSite,
            Self::Control => ReceiptProfile::Control,
            Self::Use => ReceiptProfile::Use,
        }
    }

    fn worker_arg(self) -> &'static str {
        match self {
            Self::FirstSite => "--worker",
            Self::Control => "--worker-control",
            Self::Use => "--worker-use",
        }
    }
}
const MAX_OUTPUT_ENTRIES: usize = 128;
const MIN_FREE_DISK: u64 = 16 * 1024 * 1024;
const CLEANUP_GRACE: Duration = Duration::from_millis(500);
const POLL_STEP: Duration = Duration::from_millis(5);

/// Cancellation is accepted only before the atomic commit reservation. State
/// zero is active, one is cancelled, and two reserves the terminal rename.
/// Signal handlers can request cancellation with one lock-free CAS; callers
/// cannot race an unchecked raw store against the publication gate. Tokens
/// are one-shot: create a fresh token for each publication attempt.
#[derive(Debug)]
pub struct CancellationToken(AtomicU8);

impl CancellationToken {
    #[must_use]
    pub const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    /// Returns true iff this request won before commit reservation.
    pub fn request_cancel(&self) -> bool {
        self.0
            .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) == 1
    }

    fn reserve_commit(&self) -> bool {
        self.0
            .compare_exchange(0, 2, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

impl Default for CancellationToken {
    fn default() -> Self {
        Self::new()
    }
}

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

fn replay_complete(exact_bytes: bool, directory_synced: bool) -> bool {
    exact_bytes && directory_synced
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
    CleanupUncertain,
    CompilerFailed,
    SiteCoverageMismatch,
    ControlCoverageMismatch,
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

// Disabled: the receipt digests are now computed by the wire crate's
// `receipt` module, which owns the receipt layout, so this helper has no
// caller left in the driver.
// fn sha256(bytes: &[u8]) -> [u8; 32] {
//     Sha256::digest(bytes).into()
// }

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

fn small_text(path: &Path, cap: usize) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((cap + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > cap {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn exact_limit(root: &Path, name: &str, expected: &str) -> bool {
    small_text(&root.join(name), 128).is_some_and(|actual| actual.trim() == expected)
}

fn exact_rlimit(resource: libc::__rlimit_resource_t, expected: u64) -> bool {
    let mut limit = std::mem::MaybeUninit::<libc::rlimit>::uninit();
    // SAFETY: limit points to writable storage for a valid Linux resource.
    if unsafe { libc::getrlimit(resource, limit.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: getrlimit returned success and initialized the structure.
    let limit = unsafe { limit.assume_init() };
    limit.rlim_cur == expected && limit.rlim_max == expected
}

fn private_tmpfs_has_declared_size() -> bool {
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the fixed path is NUL-terminated and stats is writable.
    if unsafe { libc::statfs(c"/tmp".as_ptr(), stats.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: statfs returned success and initialized the structure.
    let stats = unsafe { stats.assume_init() };
    stats.f_type == libc::TMPFS_MAGIC
        && stats.f_blocks.checked_mul(stats.f_bsize as u64) == Some(8 * 1024 * 1024 * 1024)
}

fn host_reserves_present() -> bool {
    let memory_kib = small_text(Path::new("/proc/meminfo"), 64 * 1024).and_then(|text| {
        text.lines().find_map(|line| {
            line.strip_prefix("MemAvailable:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
    });
    // The profile's host-/tmp reserve is checked by preflight before the
    // service starts. The service cannot traverse /proc/1/root/tmp under
    // PrivateNetwork/mount isolation (EACCES), so it must not recheck that
    // host mount through a permission-denied procfs escape hatch.
    memory_kib.is_some_and(|kib| kib >= 32 * 1024 * 1024)
        && disk_free(Path::new("/")).is_ok_and(|bytes| bytes >= 20 * 1024 * 1024 * 1024)
}

fn service_profile_present() -> bool {
    let Some(cgroup) = small_text(Path::new("/proc/self/cgroup"), 4096) else {
        return false;
    };
    let Some(relative) = cgroup.lines().find_map(|line| line.strip_prefix("0::")) else {
        return false;
    };
    let path = Path::new(relative);
    if !path.is_absolute()
        || path.components().any(|component| {
            !matches!(
                component,
                std::path::Component::RootDir | std::path::Component::Normal(_)
            )
        })
    {
        return false;
    }
    let Some(unit) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let Some(stem) = unit
        .strip_prefix("libcpg-rustfacts-profile-")
        .and_then(|name| name.strip_suffix(".service"))
    else {
        return false;
    };
    if stem.is_empty()
        || !stem
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return false;
    }
    let root = Path::new("/sys/fs/cgroup").join(relative.trim_start_matches('/'));
    exact_limit(&root, "memory.max", "17179869184")
        && exact_limit(&root, "memory.swap.max", "0")
        && exact_limit(&root, "cpu.max", "200000 100000")
        && exact_limit(&root, "pids.max", "128")
        && exact_rlimit(libc::RLIMIT_NOFILE, 256)
        && exact_rlimit(libc::RLIMIT_FSIZE, 67_108_864)
        && exact_rlimit(libc::RLIMIT_CORE, 0)
        && private_tmpfs_has_declared_size()
        && host_reserves_present()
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
    private_output_dir_with_probe(path, disk_free)
}

fn private_output_dir_with_probe(
    path: &Path,
    free_space: impl FnOnce(&Path) -> Result<u64, PublicationReason>,
) -> Result<PathBuf, PublicationReason> {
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
    admit_free_disk(free_space(&canonical)?)?;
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

#[cfg(test)]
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
        append_worker_bytes(&mut output, &buffer[..count])?;
    }
    Ok(output)
}

fn append_worker_bytes(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), PublicationReason> {
    if output
        .len()
        .checked_add(bytes.len())
        .is_none_or(|n| n > MAX_WIRE + WORKER_HEADER)
    {
        return Err(PublicationReason::OutputLimit);
    }
    output
        .try_reserve(bytes.len())
        .map_err(|_| PublicationReason::OutputLimit)?;
    output.extend_from_slice(bytes);
    Ok(())
}

fn kill_group(pid: u32) {
    if let Ok(pid) = i32::try_from(pid) {
        // SAFETY: the worker was spawned in its own process group; a negative
        // pid targets that group, including descendants that inherited stdout.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

/// How many times a scan of the process's children is repeated when a
/// thread exits during it.
const CHILD_SCAN_ATTEMPTS: usize = 16;

/// The outcome of one pass over the per-thread child lists.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ChildScan {
    /// Every thread listed at the start of the pass was still present when
    /// its child list was read.
    Stable(Vec<i32>),
    /// A thread exited during the pass. The kernel re-parents its children
    /// to another thread of the process, possibly one already read, so the
    /// lists read so far are not a consistent snapshot.
    TaskExited,
}

/// Repeats `scan` until a pass is stable, at most [`CHILD_SCAN_ATTEMPTS`]
/// times. A failed pass ends the attempt at once; passes that never
/// stabilise are refused rather than trusted. Modelled by
/// `formal/rocq/RustFactsChildScan.v` (invariants Q0 to Q2).
///
/// The published worker runs in a process with exactly one thread
/// (`prepare_worker_scope` refuses anything else), where every pass is
/// stable and this loop runs once. The retry matters for hosts with other
/// threads, which today are this crate's unit tests. There, a thread that
/// is still listed while it exits is not detected by this check; only the
/// single-thread precondition rules that out.
fn retry_unstable_scan(
    mut scan: impl FnMut() -> Result<ChildScan, PublicationReason>,
) -> Result<Vec<i32>, PublicationReason> {
    for _ in 0..CHILD_SCAN_ATTEMPTS {
        match scan()? {
            ChildScan::Stable(children) => return Ok(children),
            ChildScan::TaskExited => {}
        }
    }
    Err(PublicationReason::CleanupUncertain)
}

/// Whether `error` says the thread whose entry was being read has exited.
fn task_has_exited(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
}

/// One pass over `/proc/self/task/*/children`.
fn scan_children_once() -> Result<ChildScan, PublicationReason> {
    // Adopted grandchildren can be reparented to the thread-group leader,
    // not necessarily the thread that spawned the worker. Scan every task.
    let mut children = Vec::new();
    let tasks = fs::read_dir("/proc/self/task").map_err(|_| PublicationReason::CleanupUncertain)?;
    for (index, task) in tasks.enumerate() {
        if index >= 64 {
            return Err(PublicationReason::CleanupUncertain);
        }
        let path = task
            .map_err(|_| PublicationReason::CleanupUncertain)?
            .path()
            .join("children");
        let mut bytes = Vec::new();
        let read = File::open(&path).and_then(|file| file.take(4097).read_to_end(&mut bytes));
        match read {
            Ok(_) => {}
            Err(error) if task_has_exited(&error) => return Ok(ChildScan::TaskExited),
            Err(_) => return Err(PublicationReason::CleanupUncertain),
        }
        if bytes.len() > 4096 {
            return Err(PublicationReason::CleanupUncertain);
        }
        let names =
            core::str::from_utf8(&bytes).map_err(|_| PublicationReason::CleanupUncertain)?;
        for name in names.split_whitespace() {
            if children.len() >= 128 {
                return Err(PublicationReason::CleanupUncertain);
            }
            let pid = name
                .parse::<i32>()
                .ok()
                .filter(|pid| *pid > 0)
                .ok_or(PublicationReason::CleanupUncertain)?;
            children.push(pid);
        }
    }
    children.sort_unstable();
    children.dedup();
    Ok(ChildScan::Stable(children))
}

/// The child processes of this process, from a consistent scan.
fn direct_children() -> Result<Vec<i32>, PublicationReason> {
    retry_unstable_scan(scan_children_once)
}

fn prepare_worker_scope() -> Result<(), PublicationReason> {
    #[cfg(not(test))]
    {
        let mut tasks =
            fs::read_dir("/proc/self/task").map_err(|_| PublicationReason::UnsupportedProfile)?;
        if tasks.next().is_none() || tasks.next().is_some() {
            return Err(PublicationReason::UnsupportedProfile);
        }
    }
    if !direct_children()?.is_empty() {
        return Err(PublicationReason::UnsupportedProfile);
    }
    // SAFETY: this fixed CLI is a dedicated, single-threaded supervisor.
    // Subreaper adoption keeps even process-group-escaping descendants in its
    // bounded child set for explicit kill/reap before any Complete outcome.
    if unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) } != 0 {
        return Err(PublicationReason::UnsupportedProfile);
    }
    Ok(())
}

fn cleanup_adopted(deadline: Instant) -> bool {
    loop {
        let Ok(children) = direct_children() else {
            return false;
        };
        if children.is_empty() {
            return true;
        }
        for pid in children {
            // SAFETY: the PID was read from this dedicated supervisor's own
            // children list; a child PID cannot be reused before it is reaped.
            unsafe {
                libc::kill(pid, libc::SIGKILL);
                let mut status = 0;
                libc::waitpid(pid, &mut status, libc::WNOHANG);
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_STEP);
    }
}

fn bounded_reap(child: &mut Child, deadline: Instant) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Err(_) => return false,
            Ok(None) if Instant::now() >= deadline => return false,
            Ok(None) => thread::sleep(POLL_STEP),
        }
    }
}

fn stop_group_and_reap(child: &mut Child) -> bool {
    let deadline = Instant::now() + CLEANUP_GRACE;
    kill_group(child.id());
    let _ = child.kill();
    bounded_reap(child, deadline) && cleanup_adopted(deadline)
}

fn stop_with_reason(child: &mut Child, reason: PublicationReason) -> PublicationReason {
    if stop_group_and_reap(child) {
        reason
    } else {
        PublicationReason::CleanupUncertain
    }
}

fn peek_exited(child: &Child) -> Result<bool, PublicationReason> {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: the child PID is live or an unreaped zombie; WNOWAIT observes
    // terminal status without freeing its PID/process-group identity.
    let result = unsafe {
        libc::waitid(
            libc::P_PID,
            child.id(),
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    if result != 0 {
        return Err(PublicationReason::WorkerFailure);
    }
    // SAFETY: a successful waitid initializes siginfo, even on WNOHANG.
    Ok(unsafe { info.assume_init().si_pid() != 0 })
}

#[cfg(test)]
fn supervise_worker(
    executable: &Path,
    source_path: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
) -> Result<Vec<u8>, PublicationReason> {
    supervise_worker_for_profile(
        executable,
        source_path,
        cancelled,
        timeout,
        WireProfile::FirstSite,
    )
}

fn supervise_worker_for_profile(
    executable: &Path,
    source_path: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
    profile: WireProfile,
) -> Result<Vec<u8>, PublicationReason> {
    // Held until every exit path has killed and reaped this worker's
    // process group; see `own_child_processes`.
    #[cfg(test)]
    let _children = crate::own_child_processes();
    prepare_worker_scope()?;
    let mut child = Command::new(executable)
        .arg(profile.worker_arg())
        .arg(source_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| PublicationReason::SpawnFailure)?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = stop_group_and_reap(&mut child);
        return Err(PublicationReason::SpawnFailure);
    };
    // SAFETY: fcntl operates on this owned pipe FD. No other reader exists.
    let flags = unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_GETFL) };
    if flags < 0
        || unsafe { libc::fcntl(stdout.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
    {
        return Err(stop_with_reason(
            &mut child,
            PublicationReason::SpawnFailure,
        ));
    }
    let deadline = Instant::now() + timeout;
    let mut output = Vec::new();
    let mut buffer = [0_u8; 8 * 1024];
    let mut eof = false;
    let mut terminal = None;
    loop {
        if cancelled.is_cancelled() {
            return Err(if terminal.is_some() {
                PublicationReason::Cancelled
            } else {
                stop_with_reason(&mut child, PublicationReason::Cancelled)
            });
        }
        if Instant::now() >= deadline {
            return Err(if terminal.is_some() {
                PublicationReason::Timeout
            } else {
                stop_with_reason(&mut child, PublicationReason::Timeout)
            });
        }
        for _ in 0..16 {
            if eof {
                break;
            }
            match stdout.read(&mut buffer) {
                Ok(0) => eof = true,
                Ok(count) => {
                    if let Err(reason) = append_worker_bytes(&mut output, &buffer[..count]) {
                        return Err(if terminal.is_some() {
                            reason
                        } else {
                            stop_with_reason(&mut child, reason)
                        });
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    return Err(if terminal.is_some() {
                        PublicationReason::MalformedOutput
                    } else {
                        stop_with_reason(&mut child, PublicationReason::MalformedOutput)
                    });
                }
            }
        }
        if terminal.is_none() {
            match peek_exited(&child) {
                Ok(true) => {
                    // WNOWAIT keeps the leader PID reserved while the group is
                    // killed; only then may try_wait free that PID.
                    kill_group(child.id());
                    let Some(status) = child
                        .try_wait()
                        .map_err(|_| PublicationReason::CleanupUncertain)?
                    else {
                        return Err(PublicationReason::CleanupUncertain);
                    };
                    if !cleanup_adopted(Instant::now() + CLEANUP_GRACE) {
                        return Err(PublicationReason::CleanupUncertain);
                    }
                    if let Some(signal) = status.signal() {
                        return Err(PublicationReason::AbnormalExit(signal));
                    }
                    if !status.success() {
                        return Err(PublicationReason::WorkerFailure);
                    }
                    terminal = Some(status);
                }
                Ok(false) => {}
                Err(reason) => return Err(stop_with_reason(&mut child, reason)),
            }
        }
        if terminal.is_some() && eof {
            return Ok(output);
        }
        thread::sleep(POLL_STEP);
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
            2 => PublicationReason::SiteCoverageMismatch,
            3 => PublicationReason::UnsupportedIdentity,
            4 => PublicationReason::ControlCoverageMismatch,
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
    // The byte layout has one owner: the compiler-free wire crate, which
    // consumers also use to check the receipt.
    let result =
        encode_receipt(wire, source, worker_digest, MAX_WIRE).map_err(|error| match error {
            ReceiptError::Allocation => PublicationReason::OutputLimit,
            _ => PublicationReason::WireInvalid,
        })?;
    debug_assert_eq!(result.len(), RECEIPT_HEADER + wire.len());
    Ok(result)
}

fn check_canonical_first_site_wire(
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
    if canonical != wire || artifact.sources.len() != 1 {
        return Err(PublicationReason::WireInvalid);
    }
    Ok(())
}

fn check_canonical_use_wire(wire: &[u8], trusted: &TrustedSource) -> Result<(), PublicationReason> {
    let limits = libcpg_rust_fact_wire::events::EventLimits::local_test();
    let artifact =
        libcpg_rust_fact_wire::events::decode(wire, std::slice::from_ref(trusted), &limits)
            .map_err(|_| PublicationReason::SourceMismatch)?;
    let canonical =
        libcpg_rust_fact_wire::events::encode(&artifact, std::slice::from_ref(trusted), &limits)
            .map_err(|_| PublicationReason::WireInvalid)?;
    if canonical != wire || artifact.uses.base.sources.len() != 1 {
        return Err(PublicationReason::WireInvalid);
    }
    Ok(())
}

fn check_canonical_control_wire(
    wire: &[u8],
    trusted: &TrustedSource,
) -> Result<(), PublicationReason> {
    let limits = super::control::limits();
    let artifact =
        libcpg_rust_fact_wire::control::decode(wire, std::slice::from_ref(trusted), &limits)
            .map_err(|_| PublicationReason::SourceMismatch)?;
    let canonical =
        libcpg_rust_fact_wire::control::encode(&artifact, std::slice::from_ref(trusted), &limits)
            .map_err(|_| PublicationReason::WireInvalid)?;
    if canonical != wire || artifact.base.sources.len() != 1 {
        return Err(PublicationReason::WireInvalid);
    }
    Ok(())
}

fn check_wire(
    profile: WireProfile,
    wire: &[u8],
    trusted: &TrustedSource,
) -> Result<(), PublicationReason> {
    match profile {
        WireProfile::FirstSite => check_canonical_first_site_wire(wire, trusted),
        WireProfile::Control => check_canonical_control_wire(wire, trusted),
        WireProfile::Use => check_canonical_use_wire(wire, trusted),
    }
}

/// Validate a published receipt and its canonical fact artifact against
/// independently supplied owned source bytes and the expected worker binary.
/// This is an integrity check, not a substitute for a trusted producer path.
pub fn verify_published(
    path: &Path,
    trusted: &TrustedSource,
    expected_worker_sha256: [u8; 32],
) -> Result<PublishedArtifact, PublicationReason> {
    verify_for_profile(
        path,
        trusted,
        expected_worker_sha256,
        WireProfile::FirstSite,
    )
}

/// Verify a v2 control receipt with independent source and worker identity.
/// This check does not itself grant producer or deployment authority.
pub fn verify_control_published(
    path: &Path,
    trusted: &TrustedSource,
    expected_worker_sha256: [u8; 32],
) -> Result<PublishedArtifact, PublicationReason> {
    verify_for_profile(path, trusted, expected_worker_sha256, WireProfile::Control)
}

/// Verify a place-use receipt with independent source and worker identity.
/// This check does not itself grant producer or deployment authority.
pub fn verify_use_published(
    path: &Path,
    trusted: &TrustedSource,
    expected_worker_sha256: [u8; 32],
) -> Result<PublishedArtifact, PublicationReason> {
    verify_for_profile(path, trusted, expected_worker_sha256, WireProfile::Use)
}

fn verify_for_profile(
    path: &Path,
    trusted: &TrustedSource,
    expected_worker_sha256: [u8; 32],
    profile: WireProfile,
) -> Result<PublishedArtifact, PublicationReason> {
    let limits = Limits::local_test();
    if trusted.bytes.len() > limits.total_source_bytes
        || trusted.path_label.len() > limits.label_bytes
    {
        return Err(PublicationReason::OutputLimit);
    }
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
    if bytes.len() != metadata.len() as usize {
        return Err(PublicationReason::WireInvalid);
    }
    // Shared byte-level receipt check (formal/rocq/RustFactsReceipt.v).
    let receipt = check_receipt(&bytes, &trusted.bytes, expected_worker_sha256, MAX_WIRE)
        .map_err(|_| PublicationReason::WireInvalid)?;
    let (wire, wire_sha256, unit_identity) =
        (receipt.wire, receipt.wire_sha256, receipt.unit_identity);
    if path.file_name().and_then(|name| name.to_str())
        != Some(published_file_name(&unit_identity, profile.receipt_profile()).as_str())
    {
        return Err(PublicationReason::WireInvalid);
    }
    check_wire(profile, wire, trusted).map_err(|_| PublicationReason::WireInvalid)?;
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

fn publish_record_for_profile(
    directory: &Path,
    record: &[u8],
    cancelled: &CancellationToken,
    profile: WireProfile,
) -> Result<PublicationOutcome, PublicationReason> {
    publish_record_with_sync_for_profile(directory, record, cancelled, profile, |path| {
        File::open(path).and_then(|directory_file| directory_file.sync_all())
    })
}

#[cfg(test)]
fn publish_record(
    directory: &Path,
    record: &[u8],
    cancelled: &CancellationToken,
) -> Result<PublicationOutcome, PublicationReason> {
    publish_record_for_profile(directory, record, cancelled, WireProfile::FirstSite)
}

#[cfg(test)]
fn publish_record_with_sync(
    directory: &Path,
    record: &[u8],
    cancelled: &CancellationToken,
    sync_directory: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<PublicationOutcome, PublicationReason> {
    publish_record_with_sync_for_profile(
        directory,
        record,
        cancelled,
        WireProfile::FirstSite,
        sync_directory,
    )
}

fn publish_record_with_sync_for_profile(
    directory: &Path,
    record: &[u8],
    cancelled: &CancellationToken,
    profile: WireProfile,
    sync_directory: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<PublicationOutcome, PublicationReason> {
    let unit_identity: [u8; 32] = record[112..144].try_into().unwrap();
    let wire_sha256: [u8; 32] = record[80..112].try_into().unwrap();
    let final_path = directory.join(format!(
        "{}{}",
        hex_digest(&unit_identity),
        profile.suffix()
    ));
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
        not_cancelled: cancelled.reserve_commit(),
        stage_synced: true,
    };
    if !may_publish(gates) {
        return Err(PublicationReason::Cancelled);
    }
    match atomic_noreplace(stage.path(), &final_path) {
        Ok(_) => {
            if sync_directory(directory).is_err() {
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
            let exact_bytes = existing == record;
            if exact_bytes {
                // A prior attempt may have renamed successfully but failed
                // its directory sync. Exact bytes establish identity, not
                // durability; replay must discharge that obligation anew.
                if replay_complete(exact_bytes, sync_directory(directory).is_ok()) {
                    Ok(PublicationOutcome::Complete(published))
                } else {
                    Ok(PublicationOutcome::DurabilityUnknown(published))
                }
            } else {
                Err(PublicationReason::Collision)
            }
        }
        Err(_) => Err(PublicationReason::StageFailure),
    }
}

/// The only public path to a Complete publication. It checks the fixed T3a1
/// service identity and effective in-process limits, and requires the
/// externally qualified launcher for lifecycle/network/host-tmp properties.
/// The output directory must already exist and be private. The worker is this
/// same executable; callers cannot supply an alternative program.
/// Invoke from a dedicated, single-threaded, child-free process with a fresh
/// cancellation token; the supervisor rejects a different process scope.
pub fn supervise_publication(
    source_path: &Path,
    output_dir: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
) -> PublicationOutcome {
    supervise_for_profile(
        source_path,
        output_dir,
        cancelled,
        timeout,
        WireProfile::FirstSite,
    )
}

/// Publish a v2 control artifact through the same fixed service and full
/// compiler terminal gate as the original first-site producer.
pub fn supervise_control_publication(
    source_path: &Path,
    output_dir: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
) -> PublicationOutcome {
    supervise_for_profile(
        source_path,
        output_dir,
        cancelled,
        timeout,
        WireProfile::Control,
    )
}

/// Publish a place-use artifact (uses through a path, and borrows) through
/// the same fixed service and full compiler terminal gate.
pub fn supervise_use_publication(
    source_path: &Path,
    output_dir: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
) -> PublicationOutcome {
    supervise_for_profile(
        source_path,
        output_dir,
        cancelled,
        timeout,
        WireProfile::Use,
    )
}

fn supervise_for_profile(
    source_path: &Path,
    output_dir: &Path,
    cancelled: &CancellationToken,
    timeout: Duration,
    profile: WireProfile,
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
        // /proc/self/exe pins the running inode across on-disk path
        // replacement. In the forked child this path still names the same
        // pre-exec image; the worker cannot silently differ from the digest.
        let executable = Path::new("/proc/self/exe");
        let executable_digest = hash_file(executable, 512 * 1024 * 1024)?;
        let output = supervise_worker_for_profile(
            executable,
            snapshot.canonical_path(),
            cancelled,
            timeout,
            profile,
        )?;
        let wire = parse_worker(&output)?;
        let trusted = TrustedSource {
            path_label: snapshot
                .canonical_path()
                .to_str()
                .ok_or(PublicationReason::SourceMismatch)?
                .to_owned(),
            bytes: snapshot.bytes().to_vec(),
        };
        check_wire(profile, wire, &trusted)?;
        let record = record(wire, snapshot.bytes(), executable_digest)?;
        publish_record_for_profile(&directory, &record, cancelled, profile)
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
    worker_for_profile(source_path, WireProfile::FirstSite)
}

/// Provisional v2 worker entrypoint; the supervisor alone can publish it.
pub fn worker_main_control(source_path: &Path) -> i32 {
    worker_for_profile(source_path, WireProfile::Control)
}

/// Provisional place-use worker entrypoint; the supervisor alone can publish it.
pub fn worker_main_use(source_path: &Path) -> i32 {
    worker_for_profile(source_path, WireProfile::Use)
}

fn worker_for_profile(source_path: &Path, profile: WireProfile) -> i32 {
    if !service_profile_present() {
        return 2;
    }
    let result = SourceSnapshot::capture(&BuildSpec::one_file(
        source_path.to_path_buf(),
        PinnedCompiler::CURRENT,
    ))
    .and_then(|snapshot| match profile {
        WireProfile::FirstSite => prepare_structural(snapshot),
        WireProfile::Control => prepare_control(snapshot),
        WireProfile::Use => prepare_uses(snapshot),
    });
    let frame = match result {
        Ok(StructuralOutcome::Candidate(candidate)) => worker_frame(1, candidate.bytes()),
        Ok(StructuralOutcome::Incomplete { reason, .. }) => {
            let code = match reason {
                IncompleteReason::CompilerFailed => 1,
                IncompleteReason::SiteCoverageMismatch => 2,
                IncompleteReason::UnsupportedIdentity => 3,
                IncompleteReason::ControlCoverageMismatch => 4,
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

    #[test]
    fn all_four_formal_replay_gate_combinations_match_conjunction() {
        for exact in [false, true] {
            for synced in [false, true] {
                assert_eq!(replay_complete(exact, synced), exact && synced);
                if !synced {
                    assert!(!replay_complete(exact, synced));
                }
            }
        }
    }

    #[test]
    fn receipt_verifier_preflights_owned_source_before_file_or_hash_work() {
        let temporary = tempfile::tempdir().unwrap();
        let absent = temporary.path().join("absent.complete");
        let limits = Limits::local_test();
        let oversized_bytes = TrustedSource {
            path_label: "unit.rs".to_owned(),
            bytes: vec![0; limits.total_source_bytes + 1],
        };
        assert!(matches!(
            verify_published(&absent, &oversized_bytes, [0; 32]),
            Err(PublicationReason::OutputLimit)
        ));
        let oversized_label = TrustedSource {
            path_label: "a".repeat(limits.label_bytes + 1),
            bytes: Vec::new(),
        };
        assert!(matches!(
            verify_published(&absent, &oversized_label, [0; 32]),
            Err(PublicationReason::OutputLimit)
        ));
        let exact_boundary = TrustedSource {
            path_label: "a".repeat(limits.label_bytes),
            bytes: vec![0; limits.total_source_bytes],
        };
        assert!(matches!(
            verify_published(&absent, &exact_boundary, [0; 32]),
            Err(PublicationReason::WireInvalid)
        ));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]
        #[test]
        fn prop_d0_provisional_worker_frame_is_not_a_receipt(payload in proptest::collection::vec(any::<u8>(), 0..128)) {
            let frame = worker_frame(1, &payload).unwrap();
            prop_assert_ne!(frame.get(..8), Some(RECEIPT_MAGIC.as_slice()));
            if payload.len() < 96 {
                prop_assert!(parse_worker(&frame).is_err());
            }
        }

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

        #[test]
        fn prop_d3_complete_needs_all_independent_gates(mask in any::<u8>()) {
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
        }

        #[test]
        fn prop_d6_cancelled_reservation_forbids_commit(cancel_first in any::<bool>()) {
            let token = CancellationToken::new();
            if cancel_first {
                prop_assert!(token.request_cancel());
                prop_assert!(!token.reserve_commit());
            } else {
                prop_assert!(token.reserve_commit());
                prop_assert!(!token.request_cancel());
            }
        }

        #[test]
        fn prop_d7_incomplete_worker_status_never_parses_as_wire(code in any::<u8>()) {
            let frame = worker_frame(2, &[code]).unwrap();
            prop_assert!(parse_worker(&frame).is_err());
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
            .spawn(|| {
                let temporary = tempfile::tempdir().unwrap();
                let worker = temporary.path().join("worker");
                fs::write(&worker, b"#!/bin/sh\nprintf '\\001\\140\\000\\000\\000'\n").unwrap();
                fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
                supervise_worker(
                    &worker,
                    temporary.path(),
                    &CancellationToken::new(),
                    Duration::from_secs(2),
                )
            })
            .unwrap();
        assert_eq!(reader.join().unwrap().unwrap().len(), 5);
    }

    #[test]
    fn atomic_publication_is_idempotent_and_rejects_content_collisions() {
        // Locks the same directory more than once: see `own_child_processes`
        // for why no other test may create a child process meanwhile.
        let _children = crate::own_child_processes();
        let directory = tempfile::tempdir().unwrap();
        let cancelled = CancellationToken::new();
        // This is a filesystem-boundary test. Wire validity is tested by the
        // shared codec and by the actual fixed-binary integration fixture.
        let mut bytes = vec![0_u8; RECEIPT_HEADER + 96];
        bytes[112..144].fill(3);
        let first = publish_record(directory.path(), &bytes, &cancelled).unwrap();
        let PublicationOutcome::Complete(first) = first else {
            panic!("first no-replace rename did not commit");
        };
        let replay = publish_record(directory.path(), &bytes, &CancellationToken::new()).unwrap();
        let PublicationOutcome::Complete(replay) = replay else {
            panic!("exact byte replay was not idempotent");
        };
        assert_eq!(first.path(), replay.path());
        assert_eq!(fs::read(first.path()).unwrap(), bytes);
        bytes[RECEIPT_HEADER] ^= 1;
        assert!(matches!(
            publish_record(directory.path(), &bytes, &CancellationToken::new()),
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
        let cancelled = CancellationToken::new();
        assert!(cancelled.request_cancel());
        let bytes = vec![0_u8; RECEIPT_HEADER + 96];
        assert!(matches!(
            publish_record(directory.path(), &bytes, &cancelled),
            Err(PublicationReason::Cancelled)
        ));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn cancellation_cutoff_precedes_rename_visibility() {
        let early = CancellationToken::new();
        assert!(early.request_cancel());
        assert!(!early.reserve_commit());
        let committed = CancellationToken::new();
        assert!(committed.reserve_commit());
        assert!(!committed.request_cancel());
        assert!(!committed.is_cancelled());
        // Reservation closes cancellation even when no filesystem rename
        // has happened yet. It does not itself claim publication success.
    }

    #[test]
    fn post_rename_sync_error_is_unknown_not_incomplete() {
        // Locks the same directory more than once: see `own_child_processes`
        // for why no other test may create a child process meanwhile.
        let _children = crate::own_child_processes();
        let directory = tempfile::tempdir().unwrap();
        let mut bytes = vec![0_u8; RECEIPT_HEADER + 96];
        bytes[112..144].fill(5);
        let outcome =
            publish_record_with_sync(directory.path(), &bytes, &CancellationToken::new(), |_| {
                Err(io::Error::other("injected directory sync failure"))
            })
            .unwrap();
        let PublicationOutcome::DurabilityUnknown(artifact) = outcome else {
            panic!("visible rename with failed sync must report unknown durability");
        };
        assert_eq!(fs::read(artifact.path()).unwrap(), bytes);
        let unknown_replay =
            publish_record_with_sync(directory.path(), &bytes, &CancellationToken::new(), |_| {
                Err(io::Error::other("injected replay sync failure"))
            })
            .unwrap();
        assert!(matches!(
            unknown_replay,
            PublicationOutcome::DurabilityUnknown(_)
        ));
        let recovered = publish_record_with_sync(
            directory.path(),
            &bytes,
            &CancellationToken::new(),
            |path| File::open(path).and_then(|file| file.sync_all()),
        )
        .unwrap();
        assert!(matches!(recovered, PublicationOutcome::Complete(_)));
        assert!(fs::read_dir(directory.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .as_bytes()
                .starts_with(STAGE_PREFIX.as_bytes())
        }));
    }

    #[test]
    fn output_entry_cap_reserves_room_for_restart_cleanup() {
        // Locks the same directory more than once: see `own_child_processes`
        // for why no other test may create a child process meanwhile.
        let _children = crate::own_child_processes();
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
        let over_the_cap = lock_and_clean(directory.path()).map(drop);
        assert_eq!(over_the_cap, Err(PublicationReason::OutputLimit));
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

        let directory = tempfile::tempdir().unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            private_output_dir_with_probe(directory.path(), |_| Ok(MIN_FREE_DISK - 1)),
            Err(PublicationReason::DiskLimit)
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn unsafe_output_directory_rejects_before_disk_probe() {
        let directory = tempfile::tempdir().unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            private_output_dir_with_probe(directory.path(), |_| {
                panic!("unsafe output path must reject before any disk probe")
            }),
            Err(PublicationReason::InvalidOutput)
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    /// The three outcomes of one scan, for the properties below.
    fn scan_outcome() -> impl Strategy<Value = Result<ChildScan, PublicationReason>> {
        prop_oneof![
            3 => Just(Ok(ChildScan::TaskExited)),
            1 => prop::collection::vec(1_i32..1000, 0..4).prop_map(|c| Ok(ChildScan::Stable(c))),
            1 => Just(Err(PublicationReason::CleanupUncertain)),
        ]
    }

    /// Feeds `outcomes` to the retry loop in order and returns its result
    /// with the number of scans it consumed.
    fn run_scans(
        outcomes: &[Result<ChildScan, PublicationReason>],
    ) -> (Result<Vec<i32>, PublicationReason>, usize) {
        let mut used = 0;
        let result = retry_unstable_scan(|| {
            let outcome = outcomes
                .get(used)
                .cloned()
                .unwrap_or(Ok(ChildScan::TaskExited));
            used += 1;
            outcome
        });
        (result, used)
    }

    proptest! {
        #[test]
        fn prop_q0_children_come_only_from_a_stable_scan(
            outcomes in prop::collection::vec(scan_outcome(), 0..40),
        ) {
            let (result, used) = run_scans(&outcomes);
            if let Ok(children) = result {
                prop_assert!(used <= CHILD_SCAN_ATTEMPTS);
                prop_assert_eq!(&outcomes[used - 1], &Ok(ChildScan::Stable(children)));
                for earlier in &outcomes[..used - 1] {
                    prop_assert_eq!(earlier, &Ok(ChildScan::TaskExited));
                }
            }
        }

        #[test]
        fn prop_q1_scans_that_never_stabilise_are_refused(
            exits in CHILD_SCAN_ATTEMPTS..CHILD_SCAN_ATTEMPTS + 8,
            children in prop::collection::vec(1_i32..1000, 0..4),
        ) {
            let mut outcomes = vec![Ok(ChildScan::TaskExited); exits];
            outcomes.push(Ok(ChildScan::Stable(children)));
            let (result, used) = run_scans(&outcomes);
            prop_assert_eq!(result, Err(PublicationReason::CleanupUncertain));
            prop_assert_eq!(used, CHILD_SCAN_ATTEMPTS);
        }

        #[test]
        fn prop_q2_a_failed_scan_is_refused_at_once(
            exits in 0..CHILD_SCAN_ATTEMPTS,
            later in prop::collection::vec(scan_outcome(), 0..8),
        ) {
            let mut outcomes = vec![Ok(ChildScan::TaskExited); exits];
            outcomes.push(Err(PublicationReason::WorkerFailure));
            outcomes.extend(later);
            let (result, used) = run_scans(&outcomes);
            prop_assert_eq!(result, Err(PublicationReason::WorkerFailure));
            prop_assert_eq!(used, exits + 1);
        }
    }

    /// Regression test for the failure these invariants fix. Reading the
    /// `children` file of a thread that has exited fails with "not found";
    /// that used to be reported as `CleanupUncertain`, and is now
    /// recognised as an unstable scan.
    #[test]
    fn a_vanished_thread_entry_is_recognised_as_an_exited_task() {
        let (sender, receiver) = std::sync::mpsc::channel();
        thread::spawn(move || {
            // SAFETY: gettid has no preconditions and cannot fail.
            let thread_id = unsafe { libc::gettid() };
            sender.send(thread_id).expect("report the thread ID");
        })
        .join()
        .expect("the thread exits");
        let thread_id = receiver.recv().expect("the thread reported its ID");
        // `join` returns when the thread signals its exit; the kernel
        // removes the entry shortly afterwards. Wait for that, bounded.
        let path = format!("/proc/self/task/{thread_id}/children");
        let deadline = Instant::now() + Duration::from_secs(30);
        let error = loop {
            match File::open(&path) {
                Err(error) => break error,
                Ok(_) => {
                    assert!(
                        Instant::now() < deadline,
                        "the entry of the exited thread never disappeared"
                    );
                    thread::sleep(POLL_STEP);
                }
            }
        };
        assert!(task_has_exited(&error), "{error:?}");
        // Any other failure is not mistaken for an exited thread.
        assert!(!task_has_exited(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        assert!(!task_has_exited(&io::Error::from_raw_os_error(libc::EIO)));
    }

    /// The same failure end to end: threads start and exit while the scan
    /// runs, and every scan still returns the true (empty) child set.
    #[test]
    fn child_scan_survives_threads_exiting_during_it() {
        let _children = crate::own_child_processes();
        let stop = std::sync::atomic::AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        thread::spawn(|| {}).join().expect("a short-lived thread");
                        thread::sleep(Duration::from_millis(1));
                    }
                });
            }
            let scanned: Vec<_> = (0..500).map(|_| direct_children()).collect();
            stop.store(true, Ordering::Relaxed);
            for children in scanned {
                assert_eq!(children, Ok(Vec::new()));
            }
        });
    }

    /// Regression test for cross-test interference: supervisors on parallel
    /// threads, interleaved with other child processes of this process,
    /// must each see only their own worker. Before `own_child_processes`
    /// existed, a supervisor's cleanup killed the other threads' children
    /// and these calls failed with `CleanupUncertain` or a wrong outcome.
    #[test]
    fn concurrent_supervisors_do_not_disturb_each_others_children() {
        let temporary = tempfile::tempdir().expect("a private temporary directory");
        let crashing = temporary.path().join("crashing-worker");
        fs::write(&crashing, b"#!/bin/sh\nkill -ABRT $$\n").expect("write the crashing worker");
        fs::set_permissions(&crashing, fs::Permissions::from_mode(0o700))
            .expect("make the crashing worker executable");
        let failing = temporary.path().join("failing-worker");
        fs::write(&failing, b"#!/bin/sh\nsleep 0.05\nexit 3\n").expect("write the failing worker");
        fs::set_permissions(&failing, fs::Permissions::from_mode(0o700))
            .expect("make the failing worker executable");
        let source = temporary.path();
        thread::scope(|scope| {
            let mut threads = Vec::with_capacity(12);
            for index in 0..8 {
                let (worker, expected) = match index % 2 {
                    0 => (&crashing, PublicationReason::AbnormalExit(libc::SIGABRT)),
                    _ => (&failing, PublicationReason::WorkerFailure),
                };
                threads.push(scope.spawn(move || {
                    for _ in 0..4 {
                        assert_eq!(
                            supervise_worker(
                                worker,
                                source,
                                &CancellationToken::new(),
                                Duration::from_secs(10),
                            ),
                            Err(expected)
                        );
                    }
                }));
            }
            // Other owners of child processes, as the compile tests are.
            for _ in 0..4 {
                threads.push(scope.spawn(|| {
                    for _ in 0..4 {
                        let children = crate::own_child_processes();
                        let status = Command::new("/bin/sh")
                            .args(["-c", "sleep 0.05"])
                            .status()
                            .expect("run a short child process");
                        drop(children);
                        assert!(status.success(), "the child was not killed by a supervisor");
                    }
                }));
            }
            for handle in threads {
                handle.join().expect("no supervisor disturbed another");
            }
        });
    }

    #[test]
    fn actual_worker_abnormal_exit_is_incomplete() {
        let temporary = tempfile::tempdir().unwrap();
        let worker = temporary.path().join("crashing-worker");
        fs::write(&worker, b"#!/bin/sh\nkill -ABRT $$\n").unwrap();
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            supervise_worker(
                &worker,
                temporary.path(),
                &CancellationToken::new(),
                Duration::from_secs(2),
            ),
            Err(PublicationReason::AbnormalExit(libc::SIGABRT))
        );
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
            &CancellationToken::new(),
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
                &CancellationToken::new(),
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

        // A new session escapes the worker's process group and retains the
        // stdout pipe. The nonblocking reader must still time out, and the
        // supervisor's subreaper must kill/reap the adopted descendant.
        let escaped = temporary.path().join("escaped-worker");
        let escaped_pid_file = temporary.path().join("escaped.pid");
        fs::write(
            &escaped,
            b"#!/bin/sh\nsetsid sleep 30 &\necho $! > \"$2\"\nwait\n",
        )
        .unwrap();
        fs::set_permissions(&escaped, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            supervise_worker(
                &escaped,
                &escaped_pid_file,
                &CancellationToken::new(),
                Duration::from_millis(300),
            ),
            Err(PublicationReason::Timeout)
        );
        let escaped_pid: u32 = fs::read_to_string(&escaped_pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            !Path::new(&format!("/proc/{escaped_pid}")).exists(),
            "escaped descendant was not reaped"
        );
    }
}
