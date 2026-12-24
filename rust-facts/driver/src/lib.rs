#![feature(rustc_private)]
//! One-file pinned-rustc authority, bounded structural inventory, and
//! supervised terminal publication for the direct-local Built-MIR Copy/Move
//! first-site profile.

extern crate rustc_ast;
extern crate rustc_borrowck;
extern crate rustc_driver;
extern crate rustc_infer;
extern crate rustc_interface;
extern crate rustc_lexer;
extern crate rustc_middle;
extern crate rustc_span;
extern crate rustc_trait_selection;

mod control;
mod loans;
mod locks;
mod place_use;
mod publication;
mod resolution;
mod structural;
pub use loans::{
    BlockShape, LIVE_POINT_CAP, LOAN_ROW_CAP, LoanObservation, LoanPredicate, LoanShape, Point,
    StoredPredicate, classify_loan, classify_stored, live_extent, live_points, loan_row,
};
pub use locks::{
    Holder, LOCK_ROW_CAP, LockMethod, LockObservation, LockPredicate, NamedDefinition, Origin,
    Resource, TRACE_CAP, classify_lock, lock_row, trace_guard, trace_resource,
};
pub use place_use::{
    CapturePredicate, PathStep, PlaceEventPredicate, PlaceUsePredicate, UseAccess,
    classify_capture, classify_place_event, classify_place_use, count_candidate, wire_path,
};
pub use publication::{
    CancellationToken, PublicationObservation, PublicationOutcome, PublicationReason,
    PublishedArtifact, may_publish, supervise_control_publication, supervise_publication,
    supervise_use_publication, verify_control_published, verify_published, verify_use_published,
    worker_main, worker_main_control, worker_main_use,
};
pub use resolution::{
    Answer, CANDIDATE_CAP, CallObservation, CallPredicate, Callee, IMPL_SCAN_CAP,
    LocalTypePredicate, Selection, call_row, candidates_complete, classify_call,
    classify_local_type,
};
pub use structural::{
    BodyInventory, IncompleteReason, StructuralCandidate, StructuralOutcome, UseObservation,
};

/// Compiler operand class before the first-site support predicate is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteOperand {
    Copy,
    Move,
    Other,
}

/// Owned first-site admission observations; no caller-supplied predicate can
/// attest a compiler run or construct a producer receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SitePredicate {
    pub operand: SiteOperand,
    pub projection_empty: bool,
    pub direct_local: bool,
    pub root_span: bool,
    pub span_bounded: bool,
}

/// Relation 1 (Copy) or 2 (Move), or None when any support guard fails.
#[must_use]
pub fn classify_first_site(site: SitePredicate) -> Option<u8> {
    if !(site.projection_empty && site.direct_local && site.root_span && site.span_bounded) {
        return None;
    }
    match site.operand {
        SiteOperand::Copy => Some(1),
        SiteOperand::Move => Some(2),
        SiteOperand::Other => None,
    }
}

use rustc_driver::{Callbacks, Compilation, catch_with_exit_code, run_compiler};
use rustc_interface::interface::{Compiler, Config};
use rustc_lexer::{FrontmatterAllowed, TokenKind};
use rustc_middle::ty::TyCtxt;
use rustc_span::FileName;
use rustc_span::def_id::LOCAL_CRATE;
use rustc_span::source_map::FileLoader;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SOURCE_CAP: usize = 4 * 1024 * 1024;
const SOURCE_MAP_FILE_CAP: usize = 4096;
const EFFECTIVE_CFG_CAP: usize = 512;
const PROC_MAPS_CAP: usize = 4 * 1024 * 1024;
const COMPILER_FILE_CAP: u64 = 512 * 1024 * 1024;
const PINNED_RUSTC_PATH: &str =
    "/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu/bin/rustc";
const PINNED_SYSROOT: &str =
    "/home/dylon/.rustup/toolchains/nightly-2026-09-03-x86_64-unknown-linux-gnu";
const PINNED_RUSTC_SHA256: &str =
    "369640757edac99bfa1358946cfc2861be80ec39785416a46c06a990840facfb";
const DRIVER_DSO: &str = "librustc_driver-c48c36c68dcab4cb.so";
const PINNED_DRIVER_SHA256: &str =
    "7e6f797b101d89f250df2743542411e2929d69e756b7a9f0796697ef6fffd6e9";
const LLVM_DSO: &str = "libLLVM.so.23.1-rust-1.100.0-nightly";
const PINNED_LLVM_SHA256: &str = "6497dfd00ef05bf213c05913e4de73d9c6e688c4ad34dec791f6a8ddb90ec506";
const PINNED_VERSION: &str = "rustc 1.100.0-nightly (2e2b193f8 2026-09-02)\n\
binary: rustc\n\
commit-hash: 2e2b193f8ada105f27608b7be81c293e0d7292cb\n\
commit-date: 2026-09-02\n\
host: x86_64-unknown-linux-gnu\n\
release: 1.100.0-nightly\n\
LLVM version: 23.1.1\n";

/// This identity is exact, host- and build-specific, and intentionally not
/// inferred from a path name or a caller's assertion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinnedCompiler {
    pub release: &'static str,
    pub commit: &'static str,
    pub host: &'static str,
}

impl PinnedCompiler {
    pub const CURRENT: Self = Self {
        release: "1.100.0-nightly",
        commit: "2e2b193f8ada105f27608b7be81c293e0d7292cb",
        host: "x86_64-unknown-linux-gnu",
    };
}

/// The two admitted panic modes are fixed compiler-argument alternatives, not
/// caller-provided flag strings. The selected mode is retained in the exact
/// invocation argv and hence in the compilation-unit identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanicProfile {
    DefaultUnwind,
    ExplicitAbort,
}

/// The complete supported invocation grammar. No caller-controlled rustc
/// flag strings, external source units, path remaps, environment variables,
/// or build scripts are accepted in this first capability.
#[derive(Clone, Debug)]
pub struct BuildSpec {
    pub source_path: PathBuf,
    pub compiler: PinnedCompiler,
    pub target: String,
    pub explicit_cfg: Vec<String>,
    panic_profile: PanicProfile,
}

impl BuildSpec {
    #[must_use]
    pub fn one_file(source_path: PathBuf, compiler: PinnedCompiler) -> Self {
        Self {
            source_path,
            compiler,
            target: PinnedCompiler::CURRENT.host.to_owned(),
            explicit_cfg: Vec::new(),
            panic_profile: PanicProfile::DefaultUnwind,
        }
    }

    #[must_use]
    pub fn one_file_with_panic(
        source_path: PathBuf,
        compiler: PinnedCompiler,
        panic_profile: PanicProfile,
    ) -> Self {
        let mut spec = Self::one_file(source_path, compiler);
        spec.panic_profile = panic_profile;
        spec
    }

    fn validate(&self) -> Result<(), DriverError> {
        if self.compiler != PinnedCompiler::CURRENT {
            return Err(DriverError::CompilerMismatch);
        }
        if self.target != PinnedCompiler::CURRENT.host || !self.explicit_cfg.is_empty() {
            return Err(DriverError::UnsupportedMode);
        }
        if self.source_path.file_name().and_then(|s| s.to_str()) == Some("build.rs") {
            return Err(DriverError::UnsupportedMode);
        }
        if self.source_path.extension().and_then(|s| s.to_str()) != Some("rs") {
            return Err(DriverError::UnsupportedMode);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriverError {
    CompilerMismatch,
    UnsupportedMode,
    SourceRepresentation,
    SourceTooLarge,
    SourceRead,
    UnsupportedSourceConstruct,
    UnsupportedExternalInput,
    CompilerFailed,
    SourceMapMismatch,
    SourceNotRead,
    CleanupFailed,
    ResourceLimit,
    StructuralEncoding,
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for DriverError {}

/// Direct translation of the TLA+ and Rocq admission conjunction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmissionObservations {
    pub owned_loader: bool,
    pub compiler_identity: bool,
    pub supported_mode: bool,
    pub compilation_success: bool,
    pub compiler_equals_snapshot: bool,
    pub source_map_equals_snapshot: bool,
}

impl From<[bool; 6]> for AdmissionObservations {
    fn from(value: [bool; 6]) -> Self {
        let [
            owned_loader,
            compiler_identity,
            supported_mode,
            compilation_success,
            compiler_equals_snapshot,
            source_map_equals_snapshot,
        ] = value;
        Self {
            owned_loader,
            compiler_identity,
            supported_mode,
            compilation_success,
            compiler_equals_snapshot,
            source_map_equals_snapshot,
        }
    }
}

#[must_use]
pub fn admit_observations(o: AdmissionObservations) -> bool {
    o.owned_loader
        && o.compiler_identity
        && o.supported_mode
        && o.compilation_success
        && o.compiler_equals_snapshot
        && o.source_map_equals_snapshot
}

/// Immutable copy of the source that the custom rustc FileLoader serves.
#[derive(Clone, Debug)]
pub struct SourceSnapshot {
    spec: BuildSpec,
    path: PathBuf,
    text: Arc<String>,
    digest: [u8; 32],
}

impl SourceSnapshot {
    pub fn capture(spec: &BuildSpec) -> Result<Self, DriverError> {
        spec.validate()?;
        let path = fs::canonicalize(&spec.source_path).map_err(|_| DriverError::SourceRead)?;
        if path.file_name().and_then(|name| name.to_str()) == Some("build.rs") {
            return Err(DriverError::UnsupportedMode);
        }
        let metadata = fs::metadata(&path).map_err(|_| DriverError::SourceRead)?;
        if !metadata.is_file() {
            return Err(DriverError::UnsupportedMode);
        }
        if metadata.len() > SOURCE_CAP as u64 {
            return Err(DriverError::SourceTooLarge);
        }
        let mut file = File::open(&path).map_err(|_| DriverError::SourceRead)?;
        let mut bytes = Vec::new();
        file.by_ref()
            .take((SOURCE_CAP + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| DriverError::SourceRead)?;
        if bytes.len() > SOURCE_CAP {
            return Err(DriverError::SourceTooLarge);
        }
        if bytes.starts_with(&[0xef, 0xbb, 0xbf]) || bytes.contains(&b'\r') {
            return Err(DriverError::SourceRepresentation);
        }
        let text = String::from_utf8(bytes).map_err(|_| DriverError::SourceRepresentation)?;
        reject_external_constructs(&text)?;
        let digest: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        Ok(Self {
            spec: spec.clone(),
            path,
            text: Arc::new(text),
            digest,
        })
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }

    #[must_use]
    pub fn canonical_path(&self) -> &Path {
        &self.path
    }
}

/// Fail closed on constructs that may add a source unit or import data from
/// outside the owned snapshot. A local `extern "C" fn` definition or function
/// pointer type is admitted, but a foreign block and `extern crate` are not.
/// The three-state recognizer ignores only lexer trivia and admits no other
/// token between `extern`, the exact C ABI literal, and `fn`.
fn reject_external_constructs(source: &str) -> Result<(), DriverError> {
    #[derive(Clone, Copy)]
    enum ExternState {
        Idle,
        NeedCAbi,
        NeedFunction,
    }

    let mut offset = 0usize;
    let mut extern_state = ExternState::Idle;
    for token in rustc_lexer::tokenize(source, FrontmatterAllowed::Yes) {
        let end = offset
            .checked_add(token.len as usize)
            .ok_or(DriverError::SourceTooLarge)?;
        let part = source
            .get(offset..end)
            .ok_or(DriverError::SourceRepresentation)?;
        if matches!(token.kind, TokenKind::Frontmatter { .. }) {
            return Err(DriverError::UnsupportedSourceConstruct);
        }
        offset = end;
        if matches!(
            token.kind,
            TokenKind::Whitespace | TokenKind::LineComment { .. } | TokenKind::BlockComment { .. }
        ) {
            continue;
        }
        let identifier = if token.kind == TokenKind::RawIdent {
            part.strip_prefix("r#").unwrap_or(part)
        } else {
            part
        };
        extern_state = match extern_state {
            ExternState::Idle => {
                if token.kind == TokenKind::Ident && identifier == "extern" {
                    ExternState::NeedCAbi
                } else {
                    ExternState::Idle
                }
            }
            ExternState::NeedCAbi if part == "\"C\"" => ExternState::NeedFunction,
            ExternState::NeedFunction if token.kind == TokenKind::Ident && identifier == "fn" => {
                ExternState::Idle
            }
            ExternState::NeedCAbi | ExternState::NeedFunction => {
                return Err(DriverError::UnsupportedSourceConstruct);
            }
        };
        if matches!(token.kind, TokenKind::Ident | TokenKind::RawIdent)
            && matches!(
                identifier,
                "mod"
                    | "include"
                    | "include_str"
                    | "include_bytes"
                    | "env"
                    | "option_env"
                    | "proc_macro"
                    | "proc_macro_derive"
                    | "proc_macro_attribute"
                    | "macro_rules"
                    | "derive"
            )
        {
            return Err(DriverError::UnsupportedSourceConstruct);
        }
    }
    if !matches!(extern_state, ExternState::Idle) {
        return Err(DriverError::UnsupportedSourceConstruct);
    }
    Ok(())
}

/// Byte offsets are half-open and relative to the single exact source blob.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceCoordinate {
    canonical_path: PathBuf,
    sha256: [u8; 32],
    byte_length: u64,
    start_byte: u64,
    end_byte: u64,
}

impl SourceCoordinate {
    #[must_use]
    pub fn canonical_path(&self) -> &Path {
        &self.canonical_path
    }
    #[must_use]
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }
    #[must_use]
    pub fn byte_length(&self) -> u64 {
        self.byte_length
    }
    #[must_use]
    pub fn byte_range(&self) -> (u64, u64) {
        (self.start_byte, self.end_byte)
    }
}

/// A successful full compilation; its authority-bearing fields cannot be
/// constructed or altered by downstream crates.
///
/// ```compile_fail
/// use libcpg_rust_fact_driver::{PinnedCompiler, PreparedCompilation};
/// fn forge(value: PreparedCompilation) {
///     let PreparedCompilation { compiler: _, .. } = value;
/// }
/// ```
#[derive(Clone, Debug)]
pub struct PreparedCompilation {
    compiler: PinnedCompiler,
    rustc_binary_sha256: &'static str,
    loaded_driver_sha256: &'static str,
    loaded_llvm_sha256: &'static str,
    argv: Vec<String>,
    target: String,
    explicit_cfg: Vec<String>,
    effective_cfg: Vec<(String, Option<String>)>,
    source: SourceCoordinate,
    snapshot: SourceSnapshot,
}

impl PreparedCompilation {
    #[must_use]
    pub fn compiler(&self) -> PinnedCompiler {
        self.compiler
    }
    #[must_use]
    pub fn rustc_binary_sha256(&self) -> &str {
        self.rustc_binary_sha256
    }
    #[must_use]
    pub fn loaded_driver_sha256(&self) -> &str {
        self.loaded_driver_sha256
    }
    #[must_use]
    pub fn loaded_llvm_sha256(&self) -> &str {
        self.loaded_llvm_sha256
    }
    #[must_use]
    pub fn argv(&self) -> &[String] {
        &self.argv
    }
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }
    #[must_use]
    pub fn explicit_cfg(&self) -> &[String] {
        &self.explicit_cfg
    }
    #[must_use]
    pub fn effective_cfg(&self) -> &[(String, Option<String>)] {
        &self.effective_cfg
    }
    #[must_use]
    pub fn source(&self) -> &SourceCoordinate {
        &self.source
    }
    #[must_use]
    pub fn snapshot(&self) -> &SourceSnapshot {
        &self.snapshot
    }
}

struct OwnedLoader {
    path: PathBuf,
    source: Arc<String>,
    root_reads: Arc<AtomicUsize>,
    denied_reads: Arc<AtomicUsize>,
}

impl FileLoader for OwnedLoader {
    fn file_exists(&self, path: &Path) -> bool {
        if path == self.path {
            true
        } else {
            self.denied_reads.fetch_add(1, Ordering::SeqCst);
            false
        }
    }

    fn read_file(&self, path: &Path) -> io::Result<String> {
        if path == self.path {
            self.root_reads.fetch_add(1, Ordering::SeqCst);
            Ok(self.source.as_ref().clone())
        } else {
            self.denied_reads.fetch_add(1, Ordering::SeqCst);
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "external source denied",
            ))
        }
    }

    fn read_binary_file(&self, _path: &Path) -> io::Result<Arc<[u8]>> {
        self.denied_reads.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "binary source denied",
        ))
    }

    fn current_directory(&self) -> io::Result<PathBuf> {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no source parent"))
    }
}

struct SourceCallbacks {
    snapshot: SourceSnapshot,
    root_reads: Arc<AtomicUsize>,
    denied_reads: Arc<AtomicUsize>,
    saw_expansion: bool,
    source_map_equal: bool,
    target_equal: bool,
    effective_cfg: Vec<(String, Option<String>)>,
    scan_structural: bool,
    scan_control: bool,
    scan_uses: bool,
    inventory: Option<structural::Inventory>,
    inventory_error: Option<DriverError>,
}

#[cfg(test)]
// rustc may run the callback on a different thread from the test. Keep the
// test-only witness synchronized rather than assuming thread-local identity.
static LAST_PROVISIONAL_SCAN: std::sync::Mutex<(usize, u64, usize, bool)> =
    std::sync::Mutex::new((0, 0, 0, false));

impl Callbacks for SourceCallbacks {
    fn config(&mut self, config: &mut Config) {
        config.file_loader = Some(Box::new(OwnedLoader {
            path: self.snapshot.path.clone(),
            source: Arc::clone(&self.snapshot.text),
            root_reads: Arc::clone(&self.root_reads),
            denied_reads: Arc::clone(&self.denied_reads),
        }));
    }

    fn after_expansion<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        self.saw_expansion = true;
        #[cfg(test)]
        {
            LAST_PROVISIONAL_SCAN.lock().unwrap().2 += 1;
        }
        self.target_equal = tcx.sess.opts.target_triple.to_string() == self.snapshot.spec.target
            && tcx.sess.config.len() <= EFFECTIVE_CFG_CAP;
        if self.target_equal {
            self.effective_cfg = tcx
                .sess
                .config
                .iter()
                .map(|(key, value)| {
                    (
                        key.as_str().to_owned(),
                        value.map(|v| v.as_str().to_owned()),
                    )
                })
                .collect();
            self.effective_cfg.sort_unstable();
        }
        let files = tcx.sess.source_map().files();
        if files.len() > SOURCE_MAP_FILE_CAP {
            self.source_map_equal = false;
            return Compilation::Stop;
        }
        let mut local_count = 0usize;
        let mut local_equal = true;
        for file in files.iter().filter(|file| file.cnum == LOCAL_CRATE) {
            local_count += 1;
            local_equal &= matches!(&file.name,
                FileName::Real(name) if name.local_path() == Some(self.snapshot.path.as_path()));
            local_equal &= file
                .src
                .as_ref()
                .is_some_and(|src| src.as_bytes() == self.snapshot.bytes());
            local_equal &= file.unnormalized_source_len as usize == self.snapshot.bytes().len();
        }
        self.source_map_equal = local_count == 1 && local_equal;
        // `files()` holds the SourceMap read guard. MIR queries may import
        // metadata SourceFiles and require its write guard; release it first.
        drop(files);
        if self.scan_structural {
            if !self.source_map_equal || !self.target_equal {
                self.inventory_error = Some(DriverError::SourceMapMismatch);
                return Compilation::Stop;
            }
            match structural::scan(tcx, &self.snapshot, self.scan_control, self.scan_uses) {
                Ok(inventory) => {
                    #[cfg(test)]
                    {
                        let mut seen = LAST_PROVISIONAL_SCAN.lock().unwrap();
                        seen.0 = inventory.bodies.len();
                        seen.1 = inventory.eligible_sites;
                    }
                    self.inventory = Some(inventory);
                }
                Err(error) => {
                    #[cfg(test)]
                    {
                        LAST_PROVISIONAL_SCAN.lock().unwrap().3 = true;
                    }
                    self.inventory_error = Some(error);
                    return Compilation::Stop;
                }
            }
        }
        Compilation::Continue
    }
}

fn file_has_pinned_digest(path: &Path, expected: &str) -> Result<bool, DriverError> {
    let mut binary = File::open(path).map_err(|_| DriverError::CompilerMismatch)?;
    if binary
        .metadata()
        .map_err(|_| DriverError::CompilerMismatch)?
        .len()
        > COMPILER_FILE_CAP
    {
        return Err(DriverError::CompilerMismatch);
    }
    let mut hash = Sha256::new();
    let mut buf = Vec::new();
    buf.try_reserve_exact(64 * 1024)
        .map_err(|_| DriverError::ResourceLimit)?;
    buf.resize(64 * 1024, 0);
    let mut total = 0u64;
    loop {
        let n = binary
            .read(&mut buf)
            .map_err(|_| DriverError::CompilerMismatch)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or(DriverError::CompilerMismatch)?;
        if total > COMPILER_FILE_CAP {
            return Err(DriverError::CompilerMismatch);
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()) == expected)
}

/// Attest the actual mapped compiler DSO path and its on-disk bytes. The
/// trusted-host profile still does not claim an in-memory byte measurement.
fn loaded_dso_matches(file_name: &str, expected: &str) -> Result<bool, DriverError> {
    let mut maps = Vec::new();
    File::open("/proc/self/maps")
        .map_err(|_| DriverError::CompilerMismatch)?
        .take((PROC_MAPS_CAP + 1) as u64)
        .read_to_end(&mut maps)
        .map_err(|_| DriverError::CompilerMismatch)?;
    if maps.len() > PROC_MAPS_CAP {
        return Err(DriverError::CompilerMismatch);
    }
    let maps = String::from_utf8(maps).map_err(|_| DriverError::CompilerMismatch)?;
    let sysroot = Path::new(PINNED_SYSROOT);
    let allowed = [
        sysroot.join("lib").join(file_name),
        sysroot
            .join("lib/rustlib/x86_64-unknown-linux-gnu/lib")
            .join(file_name),
    ];
    let mut loaded: Option<PathBuf> = None;
    for line in maps.lines() {
        let Some(mapped_path) = line.split_whitespace().nth(5) else {
            continue;
        };
        if Path::new(mapped_path)
            .file_name()
            .and_then(|name| name.to_str())
            != Some(file_name)
        {
            continue;
        }
        if line.ends_with(" (deleted)") {
            return Ok(false);
        }
        let resolved = fs::canonicalize(mapped_path).map_err(|_| DriverError::CompilerMismatch)?;
        if !allowed.contains(&resolved) || loaded.as_ref().is_some_and(|path| path != &resolved) {
            return Ok(false);
        }
        loaded = Some(resolved);
    }
    match loaded {
        Some(path) => file_has_pinned_digest(&path, expected),
        None => Ok(false),
    }
}

/// Serialises, in this crate's unit tests only, every section that owns
/// child processes of the test process.
///
/// The worker supervisor in `publication` treats *every* child of its
/// process as its own: it refuses to start while any exists, and its
/// cleanup kills and reaps all of them. Production guarantees that by
/// refusing to run in a process with more than one thread. The unit-test
/// harness runs tests on parallel threads of one process, so without this
/// lock one test's supervisor kills another test's worker, or the
/// `rustc -vV` probe of [`check_compiler_identity`], and either side then
/// fails depending on timing. Holding the lock restores the production
/// precondition: one owner of the process's children at a time.
///
/// A test that locks one output directory more than once must hold it
/// too. The directory lock is an advisory `flock`, which belongs to the
/// open file, not to the descriptor. A child created by another thread
/// inherits a copy of every open file and keeps it until its `exec`
/// (the descriptors are close-on-exec). If that happens while a test
/// holds a directory lock, the lock outlives the test's own descriptor
/// for that moment, and the test's next attempt to lock the directory is
/// refused as busy.
///
/// A panicking test poisons the lock; the guarded state is the unit type,
/// so the poison carries no information and is discarded.
#[cfg(test)]
pub(crate) fn own_child_processes() -> std::sync::MutexGuard<'static, ()> {
    static CHILD_PROCESS_OWNER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    CHILD_PROCESS_OWNER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn check_compiler_identity() -> Result<(), DriverError> {
    if rustc_interface::util::rustc_version_str() != Some("1.100.0-nightly (2e2b193f8 2026-09-02)")
    {
        return Err(DriverError::CompilerMismatch);
    }
    if !file_has_pinned_digest(Path::new(PINNED_RUSTC_PATH), PINNED_RUSTC_SHA256)?
        || !loaded_dso_matches(DRIVER_DSO, PINNED_DRIVER_SHA256)?
        || !loaded_dso_matches(LLVM_DSO, PINNED_LLVM_SHA256)?
    {
        return Err(DriverError::CompilerMismatch);
    }
    // The probe is a child process until `output` has reaped it.
    #[cfg(test)]
    let children = own_child_processes();
    let output = Command::new(PINNED_RUSTC_PATH)
        .arg("-vV")
        .output()
        .map_err(|_| DriverError::CompilerMismatch)?;
    #[cfg(test)]
    drop(children);
    if !output.status.success() || output.stdout != PINNED_VERSION.as_bytes() {
        return Err(DriverError::CompilerMismatch);
    }
    Ok(())
}

/// Run full compilation from the owned source. The returned record is
/// prepared source context, not a fact table and not a publication receipt.
pub fn prepare(snapshot: SourceSnapshot) -> Result<PreparedCompilation, DriverError> {
    prepare_internal(snapshot, false, false, false).map(|(prepared, _)| prepared)
}

/// Run the same admitted full compiler path with a bounded provisional Built
/// MIR inventory. No candidate is issued for a failed full compilation.
pub fn prepare_structural(snapshot: SourceSnapshot) -> Result<StructuralOutcome, DriverError> {
    prepare_facts(snapshot, false, false)
}

/// Produce a provisional complete-v2 control candidate through the same
/// pinned compiler callback and full-exit gate as the v1 first-site path.
pub fn prepare_control(snapshot: SourceSnapshot) -> Result<StructuralOutcome, DriverError> {
    prepare_facts(snapshot, true, false)
}

/// Produce a provisional place-use candidate (uses through a path, and
/// borrows) through the same pinned compiler callback and full-exit gate.
pub fn prepare_uses(snapshot: SourceSnapshot) -> Result<StructuralOutcome, DriverError> {
    prepare_facts(snapshot, false, true)
}

/// The closed compiler-argv grammar is shared by both producer modes. In
/// particular the abort alternative cannot smuggle an arbitrary `-C` value.
fn compiler_argv(
    spec: &BuildSpec,
    executable: &str,
    source_path: &str,
    metadata_arg: &str,
) -> Vec<String> {
    let mut argv = vec![
        executable.to_owned(),
        "--crate-name".into(),
        "libcpg_probe".into(),
        "--crate-type".into(),
        "lib".into(),
        "--edition".into(),
        "2024".into(),
        "--sysroot".into(),
        PINNED_SYSROOT.into(),
        "--target".into(),
        spec.target.clone(),
    ];
    if spec.panic_profile == PanicProfile::ExplicitAbort {
        argv.extend(["-C".into(), "panic=abort".into()]);
    }
    argv.extend([
        "--emit".into(),
        metadata_arg.to_owned(),
        source_path.to_owned(),
    ]);
    argv
}

fn prepare_facts(
    snapshot: SourceSnapshot,
    scan_control: bool,
    scan_uses: bool,
) -> Result<StructuralOutcome, DriverError> {
    let declared_environment = match structural::sanitized_environment() {
        Ok(environment) => environment,
        Err(_) => {
            return Ok(StructuralOutcome::Incomplete {
                reason: IncompleteReason::UnsupportedIdentity,
                bodies: Vec::new(),
            });
        }
    };
    match prepare_internal(snapshot, true, scan_control, scan_uses) {
        Ok((prepared, Some(inventory))) => {
            if scan_control {
                structural::candidate_control(prepared, inventory, &declared_environment)
            } else {
                structural::candidate(prepared, inventory, &declared_environment)
            }
        }
        Ok((_, None)) => Err(DriverError::SourceNotRead),
        Err(DriverError::CompilerFailed) => Ok(StructuralOutcome::Incomplete {
            reason: IncompleteReason::CompilerFailed,
            bodies: Vec::new(),
        }),
        Err(error) => Err(error),
    }
}

fn prepare_internal(
    snapshot: SourceSnapshot,
    scan_structural: bool,
    scan_control: bool,
    scan_uses: bool,
) -> Result<(PreparedCompilation, Option<structural::Inventory>), DriverError> {
    snapshot.spec.validate()?;
    check_compiler_identity()?;
    let executable = std::env::current_exe().map_err(|_| DriverError::UnsupportedMode)?;
    let executable = executable.to_str().ok_or(DriverError::UnsupportedMode)?;
    let path = snapshot.path.to_str().ok_or(DriverError::UnsupportedMode)?;
    let output_dir = tempfile::Builder::new()
        .prefix("libcpg-rustfacts-driver-")
        .tempdir_in("/var/tmp")
        .map_err(|_| DriverError::UnsupportedMode)?
        .keep();
    let metadata_path = output_dir.join("unit.rmeta");
    let metadata_arg = format!(
        "metadata={}",
        metadata_path.to_str().ok_or(DriverError::UnsupportedMode)?
    );
    let argv = compiler_argv(&snapshot.spec, executable, path, &metadata_arg);
    let root_reads = Arc::new(AtomicUsize::new(0));
    let denied_reads = Arc::new(AtomicUsize::new(0));
    let mut callbacks = SourceCallbacks {
        snapshot: snapshot.clone(),
        root_reads: Arc::clone(&root_reads),
        denied_reads: Arc::clone(&denied_reads),
        saw_expansion: false,
        source_map_equal: false,
        target_equal: false,
        effective_cfg: Vec::new(),
        scan_structural,
        scan_control,
        scan_uses,
        inventory: None,
        inventory_error: None,
    };
    let exit: ExitCode = catch_with_exit_code(|| run_compiler(&argv, &mut callbacks));
    // rustc was constrained to this one output location; own cleanup is flat.
    if metadata_path.exists() {
        fs::remove_file(&metadata_path).map_err(|_| DriverError::CleanupFailed)?;
    }
    fs::remove_dir(&output_dir).map_err(|_| DriverError::CleanupFailed)?;
    if let Some(error) = callbacks.inventory_error {
        return Err(error);
    }
    let observations = AdmissionObservations {
        owned_loader: denied_reads.load(Ordering::SeqCst) == 0,
        compiler_identity: true, // linked and executable builds checked above
        supported_mode: callbacks.target_equal,
        compilation_success: exit == ExitCode::SUCCESS,
        compiler_equals_snapshot: root_reads.load(Ordering::SeqCst) > 0,
        source_map_equals_snapshot: callbacks.saw_expansion && callbacks.source_map_equal,
    };
    if !admit_observations(observations) {
        if !observations.owned_loader {
            return Err(DriverError::UnsupportedExternalInput);
        }
        if !observations.compilation_success {
            return Err(DriverError::CompilerFailed);
        }
        if !observations.compiler_equals_snapshot || !callbacks.saw_expansion {
            return Err(DriverError::SourceNotRead);
        }
        if !observations.source_map_equals_snapshot {
            return Err(DriverError::SourceMapMismatch);
        }
        return Err(DriverError::UnsupportedMode);
    }
    let length = snapshot.bytes().len() as u64;
    let source = SourceCoordinate {
        canonical_path: snapshot.path.clone(),
        sha256: snapshot.digest,
        byte_length: length,
        start_byte: 0,
        end_byte: length,
    };
    let prepared = PreparedCompilation {
        compiler: snapshot.spec.compiler,
        rustc_binary_sha256: PINNED_RUSTC_SHA256,
        loaded_driver_sha256: PINNED_DRIVER_SHA256,
        loaded_llvm_sha256: PINNED_LLVM_SHA256,
        argv,
        target: snapshot.spec.target.clone(),
        explicit_cfg: snapshot.spec.explicit_cfg.clone(),
        effective_cfg: callbacks.effective_cfg,
        source,
        snapshot,
    };
    Ok((prepared, callbacks.inventory))
}

/// Pure post-compilation gate corresponding to the Rocq/TLA+ structural
/// admission predicate. This is a decision over observations, not a producer
/// credential; callers cannot construct a `PreparedCompilation` from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructuralObservations {
    pub body_count: usize,
    pub visited_bodies: usize,
    pub ledger_count: usize,
    pub eligible_sites: u64,
    pub full_compilation_success: bool,
    pub identity_checked: bool,
    pub within_caps: bool,
}

#[must_use]
pub fn structural_candidate(observations: StructuralObservations) -> bool {
    observations.full_compilation_success
        && observations.identity_checked
        && observations.within_caps
        && observations.visited_bodies == observations.body_count
        && observations.ledger_count == observations.body_count
        && observations.eligible_sites == 0
}

/// Pure first-site post-compilation gate specified by
/// `formal/rocq/RustFactsFirstSite.v`. This is not a compiler credential.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstSiteObservations {
    pub full_compilation_success: bool,
    pub identity_checked: bool,
    pub within_caps: bool,
    pub source_checked: bool,
    pub canonical_wire: bool,
    pub body_count: usize,
    pub visited_bodies: usize,
    pub ledger_count: usize,
    pub eligible_sites: u64,
    pub emitted_rows: u64,
}

#[must_use]
pub fn complete_first_site(observations: FirstSiteObservations) -> bool {
    observations.full_compilation_success
        && observations.identity_checked
        && observations.within_caps
        && observations.source_checked
        && observations.canonical_wire
        && observations.visited_bodies == observations.body_count
        && observations.ledger_count == observations.body_count
        && observations.emitted_rows == observations.eligible_sites
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn prop_p0_panic_profile_fixed_argv_is_distinct(
            executable in "[a-zA-Z0-9/_]{1,32}",
            source in "[a-zA-Z0-9/_]{1,32}",
            metadata in "[a-zA-Z0-9/=_]{1,32}",
        ) {
            let path = PathBuf::from("unit.rs");
            let unwind = BuildSpec::one_file(path.clone(), PinnedCompiler::CURRENT);
            let abort = BuildSpec::one_file_with_panic(
                path, PinnedCompiler::CURRENT, PanicProfile::ExplicitAbort,
            );
            let default_argv = compiler_argv(&unwind, &executable, &source, &metadata);
            let abort_argv = compiler_argv(&abort, &executable, &source, &metadata);
            let mut expected = default_argv.clone();
            expected.splice(11..11, ["-C".to_owned(), "panic=abort".to_owned()]);
            prop_assert_eq!(abort_argv.as_slice(), expected.as_slice());
            prop_assert_ne!(default_argv.as_slice(), abort_argv.as_slice());
        }

        #[test]
        fn prop_p1_extern_lexer_admits_only_local_c_abi_function_pair(
            first in 0_usize..3,
            second in 0_usize..4,
            trivia in 0_usize..3,
        ) {
            let first_tokens = ["\"C\"", "\"Rust\"", "crate"];
            let second_tokens = ["fn", "{", "crate", "unsafe"];
            let separators = [" ", "\n", "/* admitted trivia */"];
            let separator = separators[trivia];
            let source = format!(
                "pub extern{separator}{}{separator}{} local() {{}}\n",
                first_tokens[first], second_tokens[second],
            );
            prop_assert_eq!(
                reject_external_constructs(&source).is_ok(),
                first == 0 && second == 0,
            );
        }
    }

    #[test]
    fn foreign_declarations_and_extern_crates_remain_outside_owned_source() {
        for source in [
            "extern \"C\" { fn host(); }",
            "extern crate std;",
            "pub extern \"Rust\" fn local() {}",
        ] {
            assert_eq!(
                reject_external_constructs(source),
                Err(DriverError::UnsupportedSourceConstruct)
            );
        }
        assert_eq!(
            reject_external_constructs("pub extern \"C\" fn local() {}"),
            Ok(())
        );
    }

    #[test]
    fn pinned_file_hash_uses_bounded_heap_scratch_on_64k_stack() {
        let temporary = tempfile::tempdir().expect("private digest fixture");
        let path = temporary.path().join("binary");
        let bytes = vec![0x5a_u8; 3 * 64 * 1024 + 7];
        fs::write(&path, &bytes).expect("write fixture");
        let expected = format!("{:x}", Sha256::digest(&bytes));
        std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                assert_eq!(file_has_pinned_digest(&path, &expected), Ok(true));
                assert_eq!(file_has_pinned_digest(&path, "wrong"), Ok(false));
            })
            .expect("64 KiB worker")
            .join()
            .expect("bounded hash uses no 64 KiB stack buffer");
    }

    #[test]
    fn production_callback_observes_eligible_body_before_e0382_terminal_failure() {
        let temporary = tempfile::tempdir().expect("private failure fixture");
        let path = temporary.path().join("unit.rs");
        fs::write(
            &path,
            b"pub struct Owned(pub String); pub fn invalid(x: Owned) { let y = x; let z = x; drop((y, z)); }\n",
        )
        .expect("write E0382 fixture");
        let snapshot = SourceSnapshot::capture(&BuildSpec::one_file(path, PinnedCompiler::CURRENT))
            .expect("capture admitted source");
        *LAST_PROVISIONAL_SCAN.lock().unwrap() = (0, 0, 0, false);
        let outcome = prepare_structural(snapshot).expect("typed terminal result");
        assert!(matches!(
            outcome,
            StructuralOutcome::Incomplete {
                reason: IncompleteReason::CompilerFailed,
                ..
            }
        ));
        {
            let (bodies, eligible, callbacks, scan_failed) = *LAST_PROVISIONAL_SCAN.lock().unwrap();
            assert!(callbacks > 0, "actual after-expansion callback must run");
            assert!(!scan_failed, "provisional scan must return an inventory");
            assert!(bodies > 0, "actual callback must visit a provisional body");
            assert!(
                eligible > 0,
                "actual callback must see the future Copy/Move site"
            );
        }
    }

    #[test]
    fn owned_loader_denies_every_nonroot_read_and_binary_read() {
        let root_reads = Arc::new(AtomicUsize::new(0));
        let denied_reads = Arc::new(AtomicUsize::new(0));
        let root = PathBuf::from("/tmp/unit.rs");
        let other = PathBuf::from("/tmp/other.rs");
        let loader = OwnedLoader {
            path: root.clone(),
            source: Arc::new("pub fn unit() {}\n".to_owned()),
            root_reads: Arc::clone(&root_reads),
            denied_reads: Arc::clone(&denied_reads),
        };
        assert!(loader.file_exists(&root));
        assert!(!loader.file_exists(&other));
        assert_eq!(
            loader.read_file(&root).expect("owned root"),
            "pub fn unit() {}\n"
        );
        assert!(loader.read_file(&other).is_err());
        assert!(loader.read_binary_file(&other).is_err());
        assert_eq!(root_reads.load(Ordering::SeqCst), 1);
        assert_eq!(denied_reads.load(Ordering::SeqCst), 3);
    }
}
