# Formal qualification of the local rustc-driver development profile

This record qualifies only `libcpg-local-rustc-dev-onefile-v1`: a fixed,
one-file compiler-query probe on `arch-workstation`. It supplements the
[initial empirical profile](../README.md), whose original
[`raw-logs.tar.gz`](../raw-logs.tar.gz) remains intact. The new source and
host-control run was made from libcpg commit
`c748459` on `codex/libcpg-rustfacts-t3a1-profile`; the archived manifest
contains its full 40-character commit. Review and verification of the final
documentation commit are separate pgmcp obligations. This is an isolated
**development** profile, not an authorization for product/provider execution,
arbitrary Cargo projects, or a proof about rustc's own native-stack use.

## Terms and trust boundary

The *probe* is `typed_probe.rs`, which uses `rustc_driver` to observe Built
MIR for each HIR body owner. These callback observations are *provisional*:
the compiler may fail after printing them. The *positive fixture* is
`positive.rs`; the *invalid fixture* is `negative.rs`, which deliberately
fails with error `E0425` after a Built-MIR observation. The *admission
wrapper* is `qualify_profile.sh`. Its success means only that the fixed
positive development probe and its audit evidence passed. The lower-level
`run_profile.sh` and `capture_profile.sh` can run controlled negative tests
but confer no admission by themselves.

A *reserve* is a pre-run reading of currently available memory or disk; it
is not an atomic reservation. A *service result* is the `systemd-run --wait`
exit; a *capture result* is the independent capped log sink exit. An
*invocation ID* identifies the exact transient user service. A *lossless
archive* is a compressed audit directory whose entries were byte-compared
with the source files before its SHA-256 was recorded.

![Colored admission state machine: reserves, identity and bounded execution can each lead to rejection; only all successful terminal gates lead to admission.](admission.svg)

## Formal contract and executable refinement

[The TLA+ model](../../../../../formal/tla/RustFactsLocalProfile.tla)
separately varies 11 Boolean observations: three reserves, compiler and
source identity, service and capture success, overflow and cancellation,
descendant cleanup, and evidence completeness. It models Ready, identity
check, reserve check, execution, and mutually exclusive terminal states.
Its safety invariants require every gate for admission. Weak fairness also
checks eventual termination of this finite decision protocol. TLC explored
4,736 distinct reachable states at depth five with no violation; this is
exhaustive over the model's 2,048 Boolean input assignments, not over all
possible operating-system executions.

[The Rocq proof](../../../../../formal/rocq/RustFactsLocalProfile.v)
establishes reserve soundness and admission soundness/completeness for
arbitrary natural-number thresholds. It uses no `Admit` or extra axiom.
The proof deliberately treats compiler, service, and evidence observations
as inputs: it cannot prove that Linux or rustc reported them truthfully.

The admission predicate is the conjunction below. Here `M`, `R`, and `T`
mean measured available memory, root-filesystem space, and host temporary
space; `m`, `r`, and `t` are their minimums. `C` and `S` mean pinned compiler
and source identity; `X` and `L` mean zero service and capture exits; `O`
and `K` mean overflow and cancellation; `D` means descendants are gone;
and `E` means the required evidence is complete. All variables after the
inequalities are Boolean.

```math
\mathrm{Admit} = (M \ge m) \land (R \ge r) \land (T \ge t)
\land C \land S \land X \land L \land \neg O \land \neg K
\land D \land E.
```

`profile_gate.sh` is the executable decision core. `preflight.sh` calls
its reserve arm. `qualify_profile.sh` calls its terminal arm after the
fixed service and evidence checks. The independent Rust test crate
[`property-tests`](../../../../../experiments/rustfacts-local-profile/property-tests/)
translates the formal invariants into executable checks. It exhausts all
64 combinations of the six terminal Boolean flags under all four
zero/nonzero service/capture classes, performs 512 generated terminal and
512 generated reserve cases, checks each reserve threshold below/at/above
its minimum, checks the largest supported signed-64-bit decimal boundary,
and rejects malformed numbers. Each changed probe or fixture is tested in
a private temporary directory against the actual source-byte validator.

| Formal obligation | Executable check | Live evidence |
| --- | --- | --- |
| `AdmittedRequiresReserves`; `reserves_sound` | Generated reserve comparisons, each one-below boundary | Three synthetic low-reserve rejects plus fresh readings before every service |
| `AdmittedRequiresIdentity`; `admit_rejects_missing_gate` | All missing-flag cases; byte mutation of each fixture | Fixed source SHA-256, pinned `rustc -vV` and binary hashes, wrong CLI/toolchain rejects; full protected-file hashes before/after |
| `AdmittedRequiresServiceAndCapture` | All four zero/nonzero exit classes | Positive zero/zero; invalid compiler 101/0; stdout 0/153 rejected by wrapper 126 |
| `AdmittedExcludesOverflowAndCancel` | Exhaustive Boolean terminal combinations | 64 MiB file limit, 1 MiB complete console-log cap, explicit cancellation |
| `AdmittedRequiresCleanupAndEvidence` | Each cleanup/evidence flag negated | Service invocation/cgroup checks, child cleanup, SHA-256 archive and byte comparison |
| `AdmittedExactlyWhenAllGatesPass`; `admit_complete` | Positive vector and generated conjunction equivalence | Exactly one fixed positive one-file probe admitted |

The abstraction-to-code argument has three levels: TLC checks the finite
protocol, Rocq proves the pure predicate over arbitrary thresholds, and
property tests compare the real shell gate to those predicates. Live
systemd controls then test whether the observed Linux enforcement agrees
with the intended profile. No one layer substitutes for another.

## Fixed input and execution algorithm

The admitted interface is deliberately narrow: `qualify_profile.sh
positive` with no extra arguments. `invalid` is an explicit negative
control and always returns nonzero. Any other mode, additional argument,
dirty task worktree, changed fixture hash, wrong host/kernel/compiler
identity, or missing reserve rejects before service admission. The three
source hashes are fixed in `profile_source_check.sh`; the service copies
all fixtures into its private 8 GiB `/tmp`, rechecks their bytes, and
compiles from that private snapshot. The probe binary and its metadata
output are also inside the private tmpfs. This is a fixed test workload,
not the general source-authority implementation assigned to T3a2.

In literate pseudocode, the admission wrapper does the following:

```text
require exactly the named positive or invalid mode
require the pinned worktree, host, kernel, clean commit and compiler bytes
require the fixed probe and fixture hashes
record literal service argv, compiler identity, host and worktree states
read fresh reserves; start only the fixed command in a capped user service
copy source into private tmpfs and recheck; run the full compiler
record service, capture and wrapper exits and all effective limits
recheck compiler, source and protected worktrees; check child cleanup
apply the formal terminal gate to every independent observation
archive every capped log and manifest; byte-compare and hash the archive
return success only if both the gate and archive verification succeeded
```

The service requests `PrivateNetwork=yes`, 16 GiB memory, no swap, 200%
CPU, 128 tasks, 900 seconds, 10-second stop timeout, control-group kill,
256 file descriptors, a 64 MiB per-file limit, zero core limit, and an
8 GiB private temporary filesystem. The host console sink is capped at
1 MiB separately. The service logs its effective cgroup and file limits,
unit properties, invocation ID, compiler/fixture hashes, fixed invocation
digest, Built-MIR body count, runtime, and peak memory/swap. Both the probe
build and compiler-query argv are serialized as NUL-delimited bytes and
Base64-encoded in the capped log, alongside independently recomputable
SHA-256 digests. Pre/post worktree snapshots hash every tracked and
non-ignored untracked file, including an already-dirty `Cargo.lock`, not
merely Git status labels. The wrapper
records its own status separately from the service and sink statuses.

## Reproduction and preserved evidence

From the isolated libcpg worktree, use the exact commands below. The
host-control suite requires access to the user systemd bus and coredump
journal. The Rust property crate is pinned and run offline with one job.

```sh
tla2sany formal/tla/RustFactsLocalProfile.tla
TLA_JAVA_OPTS='-Xmx2g -XX:+UseParallelGC' tlc -workers 1 \
  -config formal/tla/RustFactsLocalProfile.cfg \
  formal/tla/RustFactsLocalProfile.tla
coqc formal/rocq/RustFactsLocalProfile.v
PROPTEST_RNG_SEED=9231 cargo test --offline -j 1 \
  --manifest-path experiments/rustfacts-local-profile/property-tests/Cargo.toml
shellcheck experiments/rustfacts-local-profile/*.sh
experiments/rustfacts-local-profile/verify_controls.sh
```

| Archive | SHA-256 | What it preserves |
| --- | --- | --- |
| [`positive-c748459.tar.gz`](positive-c748459.tar.gz) | `2db5d032086f76cd6c7df7ce2fc93c18913255fc48c4fc065a8f7e10ab60d538` | Reconstructable inner and outer argv, full protected-file hashes, effective bounds, zero/zero/zero statuses, one Built body and manifest |
| [`invalid-c748459.tar.gz`](invalid-c748459.tar.gz) | `8636448b78b3580cda4d2ec4f2f77e2e45dbf9eed4043722251fc62ff3800f43` | Provisional Built body followed by `E0425`, service 101 and rejection |
| [`controls-c748459.tar.gz`](controls-c748459.tar.gz) | `4eb23d53febd5c65afcb1f132b7c67980703f0d3cfdce033213b15f950894ea6` | Wrong mode/argv/toolchain, 64 KiB stack receipt, reserves, output/capture overflow, crash and child cleanup; links to both qualification archives |

The earlier `83bbcbb` [positive](positive-83bbcbb.tar.gz),
[invalid](invalid-83bbcbb.tar.gz), and
[controls](controls-83bbcbb.tar.gz) archives remain as historical evidence
of the first formalized implementation. They predate the independent
review's reconstructable-argv and full-worktree-fingerprint repairs and
are not sufficient for this revision's positive criterion.

The file-output control terminated at signal 25 (`XFSZ`) inside the
private filesystem. `systemd-run` returned 1; that is a rejected service,
not an admitted result. The console-output control is more subtle: the
service returned 0 after attempting 1,050,000 bytes, but the lossless
sink stopped at exactly 1,048,576 bytes and exited 153; the wrapper
returned 126 and rejected it. The deliberate crash returned nonzero;
`coredumpctl` recorded `COREFILE none` for its exact PID. Cancellation
removed the observed child PID. The three one-unit-low reserve controls
each returned 125. The 64 KiB stack smoke records its exact NUL-delimited
command, measured stack limit and zero exit in the controls archive. The
three archives were byte-compared before their
digests were recorded. The positive archive's manifest includes literal
NUL-delimited service argv, SHA-256 identities, pre/post protected
worktree states, invocation ID, effective limits, and all terminal exits.

The first sandbox-only positive attempt could not reach the user service
bus and was rejected. It is retained outside these qualifying archives
as diagnostic evidence, not counted as a host-control pass. Earlier
pre-repair observations are preserved in the parent directory's original
archive; they remain historically useful but do not establish this
revision's admission.

## Limitations, security and follow-on ownership

The 32 GiB/20 GiB/8 GiB reserve checks are snapshots. A concurrent
process can consume resources immediately afterward. Memory, time and
file bounds limit a service but are not proofs of capacity or total host
isolation. The 64 MiB limit is per file; the 8 GiB private tmpfs supplies
the separate aggregate scratch bound. Host-side logs have their own
1 MiB cap. Source bytes and worktree states are checked before and after,
and the service uses a private copy, but this trusted-machine profile is
not an adversarial time-of-check/time-of-use security proof.

The `after_expansion` callback output must never be published as
authoritative until the full compiler invocation and lossless capture
succeed. T3a2 owns general immutable compiler-read source identity,
unsupported module/macro/build-mode rejection and exact input authority;
T3a3/T3a4 own structural frames and terminal publication. The separate
G10 host policy #7298 and post-merge libcpg baseline #7590 remain
prerequisites for final integration #7757. No code, task or worktree
outside this isolated libcpg leaf was changed by this qualification.

An independent reviewer must reproduce the formal, property, live-host,
archive and protected-worktree checks on the exact final code commit
before task #9231 may be verified. The archived candidate is evidence,
not a self-attested review verdict.
