# Isolated libcpg rustc-driver development profile: host qualification evidence

Status: candidate evidence for pgmcp task
`vinary-g5-rustfacts-t3a1-local-rustc-profile` (#9231), collected on
2026-10-02. Independent acceptance is still required. This report is
standalone evidence for a **local development** decision, not G10 product
host policy, a production driver, or a proof that rustc internals are
stack-safe.

## Scope and vocabulary

The *driver* is the future libcpg companion executable using the pinned
compiler's private APIs. A *query-context probe* is a minimal executable
that enters rustc's `after_expansion` callback and requests each HIR body
owner's Built MIR. HIR is the compiler's high-level intermediate
representation; MIR is its mid-level intermediate representation. A
*Complete* result would be a future driver's authoritative output after
the entire compiler invocation succeeds. This probe emits no such result:
its callback text is provisional, even when it says `BODY_COUNT`.

The candidate profile is `libcpg-local-rustc-dev-onefile-v1` on
`arch-workstation`. It permits only isolated, one-file, UTF-8, LF, no-BOM
development probes on this host, after a fresh reserve check. It does not
authorize build scripts, proc macros, `include!`, external modules, network
dependencies, a whole Cargo workspace, or product/provider execution.
Those input restrictions are a scope limitation here; task T3a2 must
enforce source identity and unsupported-mode rejection in the actual
driver. The output and terminal-publication semantics belong to T3a3 and
T3a4. G10 policy task #7298 remains a distinct prerequisite for final
integration task #7757.

## Reproducibility identity

| Item | Exact value |
| --- | --- |
| Source base | libcpg commit `858127a88d7b2187176a3060e6c07e87709417f8`, the accepted T3a0 wire-codec commit |
| Isolated branch | `codex/libcpg-rustfacts-t3a1-profile`, separate from primary libcpg and codec worktrees |
| Host | `arch-workstation`, Linux `7.2.8-arch1-2`, `x86_64`, systemd `262-1-arch` |
| Compiler | `nightly-2026-09-03`, rustc `1.100.0-nightly`, commit `2e2b193f8ada105f27608b7be81c293e0d7292cb`, LLVM `23.1.1` |
| Toolchain components | `rustc-dev`, `rustc`, `rust-std`, Cargo, Clippy, Rustfmt, LLVM tools and rust-docs were installed for that nightly |
| Probe API | `rustc_driver::Callbacks::after_expansion`, `TyCtxt::hir_body_owners`, `TyCtxt::mir_built(...).borrow()`; callback returns `Compilation::Continue` |
| Probe source SHA-256 | `fc98cf890f61c210fff3a898ca847033edc437af88e0d3866d44863f51a84d7c` |
| Positive fixture SHA-256 | `f7bde93e68d5ec6faa682bd79792341bbae966a95fa959539ff0e37de485132c` |
| Negative fixture SHA-256 | `f02b7df65f2cdaa50f1bab7360db386c56564bf2bf7e5e93b08815af7e127185` |
| Last qualifying probe binary SHA-256 | `0f2792e2346702f4cf582621014186200cc98cf3d445d6adb11ff41edddfe522` (generated artifact, not committed) |

The two fixture sources are exactly the checked-in bytes under
`experiments/rustfacts-local-profile/`. The positive fixture has one
function body and no module, macro, include, build script or external
dependency. The negative fixture deliberately references an undefined
name after the callback's Built-MIR observation. Neither fixture's byte
hash alone is a future compiler/source identity protocol.

## Candidate containment and observed effective values

`preflight.sh` reads current `MemAvailable` and available blocks for `/`
and `/tmp` before `run_profile.sh` starts a service. Any reading below
the specified reserve fails closed with exit 125. The limits below are
upper caps, **not** evidence that all admitted workloads fit them.

| Control | Candidate requirement | Evidence from running service |
| --- | --- | --- |
| Host reserves | 32 GiB available memory; 20 GiB free on `/`; 8 GiB free on host `/tmp` | Every qualifying run printed `PREFLIGHT_ACCEPT` with its measured values; synthetic one-unit-below-threshold cases for all three reserves exited 125 |
| Memory and swap | `MemoryMax=16G`, `MemorySwapMax=0` | cgroup `memory.max=17179869184`, `memory.swap.max=0`; observed final positive peak 12.2 MiB and compile peak 239.8 MiB, both with zero swap |
| CPU and process count | `CPUQuota=200%`, `TasksMax=128` | cgroup `cpu.max=200000 100000`, `pids.max=128`; live unit reported quota `2s` per second and 128 tasks |
| Time and cleanup | `RuntimeMaxSec=900s`, `TimeoutStopSec=10s`, `KillMode=control-group` | live unit reported `RuntimeMaxUSec=15min`, `TimeoutStopUSec=10s` and control-group kill mode; stop removed observed child PID 3684729 |
| File descriptors and output file | `LimitNOFILE=256`, `LimitFSIZE=67108864` bytes | soft/hard FD limits both 256; file-size limit 65,536 one-KiB blocks; 65 MiB private-file write terminated at `SIGXFSZ` |
| Host-side console log | `capture_profile.sh` applies a separate 1 MiB file cap and zero core limit to its lossless `tee` sink | A 1,050,000-byte stdout attempt filled the log at exactly 1,048,576 bytes; although the service exited zero, capture exited 153 and the wrapper rejected with exit 126. A separate `.result` file retains both statuses. |
| Core files | `LimitCORE=0` | effective core limit zero; deliberate `SIGSEGV` produced a coredump record with `COREFILE none` |
| Isolation | `PrivateNetwork=yes`; `TemporaryFileSystem=/tmp:rw,size=8G` | live unit reported both properties; service network namespace `net:[4026534404]` differed from host namespace `net:[4026534665]`; `/tmp` was a 2,097,152-block, 4096-byte-block tmpfs |
| Build discipline | Pinned offline inputs; Cargo, if used, must be `--offline -j 1` with target dir inside private `/tmp` | These controls invoked rustc directly, so no Cargo execution or dependency fetch was claimed. The service set `CARGO_TARGET_DIR=/tmp/cargo-target`. |

The live property inspection and inside-service cgroup/rlimit inspection
are both preserved in `lifecycle.log` and `inspect.log`. The service is a
transient **user service**, not a scope; every invocation used the same
property set in `run_profile.sh`. The host kernel and limits must be
requalified if the host or systemd configuration changes.

## Qualifying controls and results

The exact commands are the checked-in scripts plus the archived logs.
For example, from the worktree root, a positive run is:

```sh
experiments/rustfacts-local-profile/capture_profile.sh \
  positive-final libcpg-rustfacts-profile-positive-final-20261002 wait \
  /home/dylon/.cargo/bin/rustup run nightly-2026-09-03 \
  ./typed_probe --crate-type lib --edition 2024 --emit metadata \
  positive.rs -o positive.rmeta
```

The probe was compiled with `rustup run nightly-2026-09-03 rustc
typed_probe.rs -o typed_probe -C prefer-dynamic` under the same reserve-gated,
log-capped service. The final compile completed in 2.276 s service runtime
with 239.8 MiB peak memory and no swap. Both the service run and the log
capture must succeed for a positive result. `shellcheck` accepted every
checked-in shell script without diagnostics.

| Control | Expected disposition | Observed disposition and archive entry |
| --- | --- | --- |
| Pinned one-file probe | Full compiler success; exactly one Built body; lossless log capture | Service and capture both exited 0, `BODY identity Built`, `BODY_COUNT 1`, 70 ms, 12.2 MiB peak, zero swap; `positive-final.log` and `positive-final.result` |
| Invalid compiler input | Callback output must not be authoritative | Callback printed `BODY invalid Built`, then rustc `E0425`; service exited 101 and capture exited 0; `invalid-final.log` and `invalid-final.result` |
| File-size ceiling | Oversized output must not complete | A 65 MiB write to the private tmpfs terminated at signal 25 (`SIGXFSZ`), service failure; `fsize-gated.log` |
| Console-log ceiling | Oversized stdout must not be admitted even if service succeeds | A 1,050,000-byte stream filled the 1 MiB host log cap, capture exited 153, and wrapper exited 126 despite service exit 0; `stdout-final.log` and `stdout-final.result` |
| Cancellation and descendant cleanup | Stop must remove parent and child | Child PID 3684729 observed, unit stopped, `kill -0` found no surviving child; `lifecycle.log` |
| Core suppression | Crash must not persist a core file | Deliberate signal 11 (`SIGSEGV`), service failure; coredump record reported `COREFILE none`; `core-gated-r2.log`, `coredump-list-escalated.log` |
| Low-reserve rejection | No service admission below any threshold | Memory, root-disk and host-`/tmp` one-unit-low synthetic cases each exited 125; respective `preflight-synthetic-low-*.log` files |

`systemd-run` calls the SIGXFSZ and SIGSEGV outcomes `core-dump`, which
describes the terminating signal, **not** the existence of an on-disk core
file. The independent coredump listing is why the report says no core
artifact, rather than inferring that from the service result.

## Raw evidence and audit trail

The complete under-cap console logs, including exploratory ungated runs and
the first core-control command's failed shell quoting, are preserved in
[`raw-logs.tar.gz`](raw-logs.tar.gz). Those exploratory attempts are not counted
as qualifying passes. The final compiler cases are the `*-final.log`
and `*-final.result` files; `lifecycle.log`, `inspect.log`, the reserve
test logs and the clean shellcheck logs cover the other controls. The
deliberately truncated `stdout-final.log` is a **rejected overflow control**, not a complete run log
or accepted workload. Nothing was omitted to make the profile appear
stronger.

The archive SHA-256 is
`9e38dc9181a79e23d1961a3190da784f828729cae5a95e1128e41eb9629d44a9`.
It was extracted into an independent temporary directory and `diff -qr`
against the original log directory returned zero, establishing a lossless
copy of every source log. The archive is an evidence artifact, not a
compiler cache. The source scripts and fixtures remain text files under
`experiments/rustfacts-local-profile/` for direct inspection.

The pgmcp bug gate first skipped inside the restricted shell because it
could not reach the user service; `bug-gate.log` records that attempt.
Rerunning with user-service access passed: no open bugs were anchored to
the 12 changed files. The successful output is preserved as
`bug-gate-escalated.log`. A skipped check is not counted as a pass.

## Admission decision and remaining obligations

The measured controls support a bounded **candidate** for isolated
development of the one-file rustc companion on this host. They do not
establish a production capacity envelope or success for arbitrary Rust
projects. In particular:

1. `after_expansion` observations remain provisional until full rustc
   success. A future driver must buffer and atomically publish only after
   exit zero, with typed incomplete outcomes for all other exits.
2. This host profile does not validate rustc's internal native-stack
   behavior or prove 64 KiB stack safety for future crate-owned code.
3. Source-snapshot byte equality, module/macro/build-mode rejection and
   one-file authorization are implementation duties for T3a2 and later
   source leaves, not accomplishments of this host probe.
4. The final integration and any provider execution still require the
   independently verified libcpg post-merge baseline #7590 and G10
   coexistence policy #7298. Neither gate was changed by this task.
5. An independent reviewer must check the raw logs, archive digest,
   scripts, limits, clean protected worktrees, and scope before pgmcp can
   mark task #9231 verified. No self-attested pass is asserted here.

For the compiler-fact semantic rationale and the earlier typed Copy/Move
feasibility controls, see
[`rustc-built-mir-fact-feasibility.md`](../../rustc-built-mir-fact-feasibility.md).
