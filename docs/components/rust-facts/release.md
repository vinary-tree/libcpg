# Using the Rust compiler facts: integration guide and release record

This page is for a project that wants to use
[`libcpg::rustfacts`](README.md), such as pgmcp. It says what the
component provides, how to depend on it, how to produce and consume fact
files, which compiler phase each fact comes from and what that means for
generic code, and what evidence stands behind this release. It ends with
what is not done.

## Terms

| Term | Meaning |
|---|---|
| fact | one statement the Rust compiler made about a source file, such as "this expression was moved" |
| driver | the program under `rust-facts/driver` that runs the compiler and writes facts |
| fact file | what the driver publishes for one source file: a receipt followed by the facts |
| profile | which facts a fact file carries; the driver has three |
| ingest | check and decode a fact file for one exact source text |
| join | attach ingested facts to graph nodes by exact byte range |
| refinement | rerun a syntactic analysis and set aside findings a fact contradicts |
| compilation | one run of one compiler on one file with one configuration; facts hold for it only |

## What the component provides

Each row is a question syntax cannot answer and the compiler can.

| Fact family | Profile | Join | What a consumer gets |
|---|---|---|---|
| whole-variable copy or move | `--publish`, `--publish-use` | `join_sites` | `borrow_check_with_facts`: false use-after-move findings on `Copy` values removed |
| field and element copy, move, borrow | `--publish-use` | `join_place_uses` | `borrow_check_with_all_facts`: also moves of different fields, and receivers a call only borrowed |
| storage and drop points | `--publish-use` | `join_variable_lifetimes` | where each variable's storage starts, ends and is dropped |
| closure captures and awaits | `--publish-use` | `join_captures`, `join_suspensions` | what a closure captures and how; which variables are in scope across an await |
| call resolution and variable types | `--publish-use` | `join_call_resolutions`, `join_local_types` | the one definition a call reaches, or its candidates; `Copy`, `Send`, `Sync`, needs-drop per variable; `refine_authz_with_resolutions`; `call_overrides` and `analyze_effects_with_facts`: [summaries over the compiler's call graph](README.md#summaries-over-the-compiler-resolved-call-graph) |
| loans and stored variables | `--publish-use` | `join_loans`, `join_stored_variables` | `borrow_check_with_loan_facts`: conflicts with a borrow that had ended removed; `cancellation_drops`: what a cancelled await drops |
| control flow | `--publish-control` | `join_bodies`, `join_calls` | `control_summary`: whether a function can unwind, and its call classes |

`reconcile` reports, per family, how many facts attached to the graph
and why the others did not. `FactStore` holds site and control facts for
many files, indexed by source text.

## Depending on it

```toml
[dependencies]
libcpg = { git = "…", rev = "…", features = ["rust-facts", "lang-rust"] }
```

`rust-facts` adds only the stable wire codec (`rust-facts/wire`, a path
dependency inside this repository). libcpg never links the compiler.
`lang-rust` is needed to build a graph from Rust source.

## The pipeline, end to end

`examples/rust_facts_pipeline.rs` is compiled and run by
`scripts/verify-rust-facts.sh`. Its steps are the ones a consumer writes:

```rust
// 1. Which driver to trust, and how large a file to accept.
let policy = UseIngestPolicy { expected_worker_sha256, limits: UseWireLimits::local_test() };

// 2. Read the fact file for this exact source text and path.
let facts = ingest_published_uses(FACT_FILE, SOURCE.as_bytes(), LABEL, &policy)?;
let site_policy = IngestPolicy { expected_worker_sha256, limits: policy.limits.uses.base };
let site_facts = ingest_published(FACT_FILE, SOURCE.as_bytes(), LABEL, &site_policy)?;

// 3. Build the graph and keep the source text with it.
let cpg = TreeSitterCpgBuilder::new().build(SOURCE, Language::Rust)?.with_source_code(SOURCE);

// 4. How completely do the facts attach?
let report = reconcile(&cpg, &facts)?;

// 5. Refine the ownership check of every function.
let sites = join_sites(&cpg, &site_facts)?;
let uses = join_place_uses(&cpg, &facts)?;
for function in cpg.functions() {
    let refined = borrow_check_with_all_facts(&cpg, function.id, &sites, &uses)?;
}

// 6. What does each call reach?
let resolutions = join_call_resolutions(&cpg, &facts)?;
```

On the committed `place_use.rs` fixture it prints:

```text
266 of 292 facts attached to a graph node
ownership findings: 2 from syntax, 0 after the facts (1 set aside with a stated reason, the rest by copy facts)
calls: 5 reach one definition in this file, 24 one outside it, 0 one of several, 1 not resolved
```

### Producing fact files

See [Producing a fact file](README.md#producing-a-fact-file). In short:
build `rust-facts/driver-cli` with `nightly-2026-09-03`, start it inside
the resource-limited service profile, and give it one source file and an
existing owner-only output directory, both as absolute paths. A consumer
must keep three things per file: the fact file, the SHA-256 of the driver
executable, and the absolute path the source had when compiled.

### What a consumer must handle

| Situation | What happens | What to do |
|---|---|---|
| the source was edited after the facts were made | ingest refuses (source digest) | analyse without facts, or republish |
| the file uses `mod`, `derive`, `macro_rules!`, or another crate | the driver refuses it | analyse without facts |
| the file does not compile | the driver publishes nothing | analyse without facts |
| a fact has no graph node with its range | it is listed by `reconcile` and changes nothing | nothing |
| the file is larger than the budget | ingest refuses | raise the budget deliberately |

In every case the syntactic analyses still run and report what they
would have reported without facts. A refinement only sets findings
aside. The one consumer that adds findings, the
[lock-order report](README.md#which-locks-are-taken-and-in-what-order),
returns them separately and says when a fact file does not report locks.

## Where each fact comes from in the compiler

The compiler lowers a function in stages. The driver reads two of them,
and which one matters for what a fact means.

| Stage | What exists there | Families read from it |
|---|---|---|
| type checking and trait selection of the body as written | types of variables, which definition a call names, closure captures | call resolution, variable types, captures |
| the first control-flow form of the body (MIR as first built), and the borrow checker that runs on it | basic blocks, copies and moves, storage and drop points, loans, awaits | copy and move, place uses, storage and drops, control flow, loans, suspensions |
| later stages: optimisation, the state machine of an async body, code for each instantiation | — | none |

Three consequences:

- **Generic code is described once, not per instantiation.** A function
  `fn f<T: Shape>(x: T)` has one set of facts. A call on a `T` is
  reported as generic, with the candidate implementations and whether
  that list is complete; it is not resolved for each type `f` is used
  with. A type property of `T` that reads `DoesNotHold` means "not
  guaranteed by the bounds".
- **Async state machines are not described.** The state numbers and
  stored fields are made in a later stage. What an await keeps is
  reported from the borrow checker's view instead
  ([`join_stored_variables`](README.md#what-an-await-keeps)).
- **Optimisation does not affect any fact.** A copy the optimiser would
  remove is still a copy.

## Evidence for this release

Recorded on 2026-12-24 for the tree this page is committed with.

| Check | Command | Result |
|---|---|---|
| whole repository | `scripts/verify.sh` | every gate passes |
| component | `scripts/verify-rust-facts.sh` | wire tests and lint, formal gate, feature tests, both examples pass |
| formal models | `scripts/verify-rust-facts-formal.sh` | 26 Rocq models, 169 invariants, no assumptions; each invariant has a same-named property test |
| feature tests | `cargo test --features rust-facts,lang-rust --lib rustfacts` | 178 pass |
| driver | `scripts/verify-rust-facts.sh --driver` (pinned `nightly-2026-09-03`) | every test binary of the driver passes; lint clean |
| differential controls | `scripts/rust_facts_controls.py all` | rustc, CodeQL, Prusti and Miri: no disagreement |
| control self-tests | `scripts/rust_facts_controls.py --self-test all` | each of the four contradicts a planted wrong fact |
| scale | `rustfacts::scale_tests`, `benches/rust_facts.rs` | 64 KiB stack; ingest and joins 1.65 ms for 123 bodies |
| tampering | `rustfacts::tamper_tests` | every single-bit change of a fact file refused |

The driver and wire crates changed in this release: both gained the
lock-acquisition rows. All twelve fixture fact files were published
again by the new driver executable. A fact file from the previous driver
is still accepted and reads as not reporting locks
(`a_fact_file_published_before_lock_facts_says_nothing_about_locks`).

Related pages: [differential controls](controls.md),
[performance](performance.md),
[compatibility and security](compatibility-and-security.md),
[consumer map](consumer-map.md).

## What is not done

- **One file at a time.** The driver compiles one dependency-free file.
  Multi-file crates, crates with dependencies, and files with `derive`
  get no facts. This is the largest practical limit for a consumer.
- **Lock ordering covers `std::sync` locks in statics and struct
  fields.** Other lock libraries, locks in locals and parameters, and
  the cases listed under
  [its limits](README.md#what-this-family-does-not-carry-2) are not
  ordered.
- **May-happen-in-parallel and atomicity gained nothing.** No fact says
  which functions are started as threads or tasks; the
  [consumer map](consumer-map.md#analyses-with-nothing-to-refine-on-rust)
  gives the reasons.
- **Only effect summaries are solved over the compiler's calls.** Taint,
  null-flow, heap and exception summaries can take the same override map
  but have no entry point here.
- **No downstream consumer is wired up.** libcpg provides the API; no
  change was made to pgmcp or any linter.
- **The open findings** F2 to F5 and F7 of the
  [security review](compatibility-and-security.md#findings).
- **Not on crates.io.** The component is consumed by git revision.
