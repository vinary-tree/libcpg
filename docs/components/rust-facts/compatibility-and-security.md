# Compatibility and security of the Rust compiler facts

This page is a review of [`libcpg::rustfacts`](README.md) and its driver
from two angles: **which inputs and toolchains are supported**, and
**what a wrong or hostile input can do**. It states what is enforced,
where that is tested, and what is not covered. Findings are numbered
and none is hidden in prose.

## Terms

| Term | Meaning |
|---|---|
| driver | the program under `rust-facts/driver` that runs the Rust compiler and publishes facts |
| fact file | the file the driver publishes for one source file |
| receipt | the 144-byte header of a fact file: SHA-256 digests of the driver executable, the source and the facts |
| caller | the program that links libcpg and ingests fact files |
| service profile | the resource limits the driver requires of the process that runs it |
| refinement | setting a syntactic finding aside because a fact contradicts it |

## Who is trusted with what

![The source is untrusted; the driver refuses or compiles it under limits and publishes facts with a receipt into an owner-only directory; the file at rest is protected only by permissions; libcpg checks it against what the caller supplies, attaches facts by exact byte range, and can only set a finding aside](../../diagrams/rust-facts-trust-boundary.svg)

| Party | Trusted for | Not trusted for |
|---|---|---|
| source file | nothing | anything: it is compiled, never executed |
| driver executable | reporting what the compiler did | — it is identified by its digest, which the caller chooses to trust |
| fact file at rest | nothing beyond its permissions | integrity against its owner: the receipt is not a signature |
| caller | the source text, the path, the driver digest and the budgets it passes | — |

## What is supported

The driver supports exactly one configuration. Anything else is refused
before the compiler runs.

| Dimension | Supported | Otherwise |
|---|---|---|
| compiler | the pinned `nightly-2026-09-03`, checked by its identity | refused |
| target | the host the driver runs on (qualified on x86-64 Linux) | refused |
| edition | 2024 | not configurable |
| crate | one `.rs` file compiled as a library, no dependencies | not configurable |
| configuration flags | none (`cfg` is empty) | refused |
| source size | at most 4 MiB | refused |
| source encoding | UTF-8, no byte-order mark, LF line ends | refused |
| source constructs | no `mod`, `include!`, `include_str!`, `include_bytes!`, `env!`, `option_env!`, procedural macros, `macro_rules!` or `derive` | refused |
| operating system | Linux with cgroup v2 (the service profile is read from it) | refused |

The compiler interface the driver uses is not stable between compiler
versions, which is why one version is pinned. Supporting another means
rebuilding and requalifying the driver; a fact file from a driver with
another digest is refused by a caller that expects this one.

The libcpg side does not run the compiler. It only reads fact files,
through the wire crate, which builds on stable Rust.

## What a hostile source file can do

The source is compiled, not run. The refused constructs are the ones
through which compiling could read another file, read the environment,
or run code:

| Route | Closed by |
|---|---|
| reading other files (`mod`, `include*`) | refused construct; the compiler is served the owned copy only |
| reading the environment (`env!`, `option_env!`) | refused construct; the driver runs with an allow-listed environment |
| running code at compile time (procedural macros, `derive`, build scripts) | refused constructs; no dependencies, so no build script |
| exhausting memory, CPU, processes, disk or time | the service profile: 16 GiB memory, no swap, two CPUs, 128 processes, 256 open files, 64 MiB per file, no core dumps, a private temporary file system, and a timeout of at most 300 s |
| leaving a process behind | the worker runs in its own process group, which is killed and reaped on any failure |
| a partial or misleading output | publication requires a clean exit and a complete, canonical result; the file appears by atomic rename or not at all |

These are the driver's own rules; its tests and models are in
[`rust-facts/driver`](../../../rust-facts/driver/README.md) and its
[adversarial qualification](../../../rust-facts/driver/docs/adversarial-qualification.md).
This review did not repeat them. What it added is below.

## What a changed fact file can do

Nothing: it is refused. `src/rustfacts/tamper_tests.rs` takes a
committed fact file of 29,387 bytes and requires ingestion to refuse

- each of the 29,387 files that differ from it in one bit (one bit in
  every byte position);
- every truncation tried, including each of the first and last 512
  lengths, and the file with one byte appended;
- the right file with a source that differs in one byte, with another
  path, or for a caller that expects another driver digest.

Limits on what this shows: it is one file, and one bit per byte, not all
eight. The receipt's digests are SHA-256
([FIPS 180-4](https://doi.org/10.6028/NIST.FIPS.180-4)); the test
checks that every byte is covered by a check, not the strength of the
hash.

## What an oversized fact file can do

The caller passes budgets for rows, bodies and bytes; a file over any of
them is refused. See [performance](performance.md#bounds-that-refuse),
where each budget is set one below a real file's size and the refusal is
required.

## What a wrong fact can do

A fact can only set a finding aside. It cannot add one, and a missing
fact changes nothing. So the worst a wrong fact can do is **hide a
finding that a syntactic analysis would have reported**.

Three things stand against that:

- **Attachment is exact.** A fact is used only at the graph node whose
  byte range equals the fact's, on source text whose digest the receipt
  carries. Facts of another text or compilation are refused by every
  join.
- **Each refinement rule is modelled.** Every rule has a Rocq model with
  no assumptions and a property test per invariant
  ([verification](README.md#verification)).
- **The facts are compared with independent tools.** rustc's borrow
  checker, CodeQL, Prusti and Miri each confirm a fact family on a
  fixture, and each control is shown to fail on a planted wrong fact
  ([differential controls](controls.md)).

## Findings

| # | Finding | Severity | Status |
|---|---|---|---|
| F1 | The receipt is not a signature. Anyone who can write a fact file can write a matching receipt, including the expected driver digest. | by design | documented; protect fact files with file permissions, or sign them outside libcpg |
| F2 | Publishing the same source twice gives different files. Of 29,387 bytes, 165 differ: the identity and digests in the header, a few bytes of the input record, and the trailing check. The bytes between those regions, which hold the fact rows, are equal. A likely cause is the temporary output path in the compiler arguments the driver records; this was not confirmed. | low | open; fact files cannot be compared or de-duplicated by their bytes. [`FactStore`](README.md#holding-facts-for-many-files) indexes by source text, so it is unaffected |
| F3 | A fact file records the absolute path the source had when it was compiled, and ingestion requires the caller to pass the same path. The path reveals directory layout, and a file compiled in one place cannot be ingested as-is for the same text elsewhere. The committed fixtures carry the path of the scratch directory they were published in. | low | open; a consumer must compile the file where it will be analysed, or record the path alongside |
| F4 | The service profile's limits are read from the control group and resource limits. Network isolation is not among the limits the driver checks; it is up to whoever starts the driver. | low | open; start the driver with networking disabled, as the fixtures were (`PrivateNetwork=yes`) |
| F5 | The authorization refinement proves "this identifier is the function's own parameter" partly from the parsed tree, not from the compiler: the scalar-type and no-items conditions. Nine rounds of automated review each found a way to defeat an earlier form, and each was fixed. | medium | mitigated by refusing on any doubt; the rule now applies only to primitive scalar arguments in functions with no items or macro calls. A compiler-backed answer needs a new field in the fact format |
| F6 | Facts hold for one compilation: one compiler, target, and set of flags, of one file. Conditional code (`cfg`) and other instantiations of generic code are not covered. | by design | documented in the [trust boundary](README.md#trust-boundary) |
| F7 | The differential controls cover four fact families on one fixture each. Storage ranges, loans, captures and variable types have no independent control. | low | open; documented in [controls](controls.md#what-the-controls-do-not-cover) |

No finding lets a fact file or a source file make libcpg report less
than it would without facts, short of a wrong fact from the trusted
driver itself or F5.

## What this review did not do

- It did not audit the driver's code line by line; it relies on the
  driver's own tests, models and adversarial qualification.
- It did not fuzz ingestion with a coverage-guided fuzzer. The tamper
  tests are exhaustive over single-bit changes of one file, and the wire
  crate has its own property tests.
- It did not test any target other than x86-64 Linux, or any compiler
  other than the pinned one.
- It did not assess the supply chain of the pinned toolchain.

## References

- National Institute of Standards and Technology. *Secure Hash Standard
  (SHS)*, FIPS PUB 180-4, 2015.
  [doi:10.6028/NIST.FIPS.180-4](https://doi.org/10.6028/NIST.FIPS.180-4)
