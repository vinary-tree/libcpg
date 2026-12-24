# Performance, stack and resource bounds of the Rust compiler facts

This page answers three questions about [`libcpg::rustfacts`](README.md):
how long each step takes on a file of realistic size, how much native
stack it needs, and what stops an oversized or hostile fact file. Every
number here comes from a committed fixture and a command that can be
rerun.

## Terms

| Term | Meaning |
|---|---|
| fact file | the file the driver publishes for one source file |
| ingest | check a fact file's receipt, decode it, and admit its rows |
| join | attach the admitted rows to graph nodes by exact byte range |
| refinement | rerun a syntactic analysis and set aside the findings a fact contradicts |
| budget | the caller's limits on rows, bodies and bytes (`UseWireLimits`), checked during ingest |
| body | one function, closure or async block the compiler built |

## The scale fixture

`tests/fixtures/rust-facts/scale.rs` is generated to stress three
dimensions at once. The driver published its fact file like any other.

| Dimension | Content | Size |
|---|---|---|
| deep place | a field read through 32 nested structs (`value.inner. … .count`) | 33 steps |
| deep control | 32 nested `if` statements in one function | depth 32 |
| wide file | functions `wide_0` … `wide_119`, each copying one field and moving another, then calling `measure` | 120 functions |

| Measure | Value |
|---|---|
| source | 937 lines, 23,582 bytes |
| graph | 4,262 nodes |
| fact file | 223,913 bytes |
| bodies | 123 |
| place-use rows | 844 |
| storage and drop event rows | 970 |
| call rows | 242 |
| variable-type rows | 366 |
| loan rows | 121 |

## Time per step

`benches/rust_facts.rs` (Criterion) runs each step a caller performs per
file. Mean of the reported interval, one pinned core:

| Step | Time | Share of the fact pipeline |
|---|---|---|
| build the graph from source (for comparison; not part of the facts) | 16.2 ms | — |
| ingest the fact file | 1.02 ms | 62 % |
| join place uses | 447 µs | 27 % |
| join variable lifetimes | 93 µs | 6 % |
| join call resolutions | 45 µs | 3 % |
| join variable types | 42 µs | 3 % |
| **facts, ingest and all four joins** | **1.65 ms** | 100 % |
| refined borrow check of the 120 wide functions | 5.44 ms (45 µs each) | — |

```text
build graph   ████████████████████████████████████████  16.2 ms
ingest        ██▌                                        1.02 ms
join uses     █                                          0.45 ms
other joins   ▍                                          0.18 ms
```

Ingesting and joining the facts costs about one tenth of building the
graph they are attached to. Ingest is the largest step; it was not
profiled, so its own breakdown is not known.

**Conclusion: no step is a bottleneck, and nothing was optimised.** The
fact pipeline is a small fraction of work the caller already does. The
measurements are recorded so that a later regression is visible.

### How it was measured

| Item | Value |
|---|---|
| command | `taskset -c 8 cargo bench --locked --features rust-facts,lang-rust --bench rust_facts -- --warm-up-time 2 --measurement-time 5` |
| CPU | AMD Ryzen Threadripper PRO 5975WX, 32 cores; the benchmark pinned to core 8 |
| frequency | governor `performance`, boost enabled |
| compiler | rustc 1.97.0-nightly (2026-04-20), `bench` profile |
| machine load | load average 9.4 on 64 hardware threads; other work was running |
| date | 2026-12-24 |

The machine was not idle, so treat the figures as accurate to roughly
ten percent. Criterion's own intervals were within one percent of the
mean on each step.

## Native stack

Every step runs on a **64 KiB stack**. The test
`rustfacts::scale_tests::every_step_fits_a_64_kib_stack_and_finds_what_the_fixture_holds`
runs ingest, all the joins, and the refined borrow check of all 120
functions on a thread with a stack of that size, and checks their
results: 120 copies and 120 moves attached, 120 use-after-move findings
without facts and none with them.

The bound is shown for this fixture, by this test; it is not a proof
for deeper inputs. Parsing the source and building the graph are
tree-sitter's and the graph builder's work and are not covered: the
test gives them the ordinary thread stack.

## Bounds that refuse

A fact file is input from another program. A file over one of the
caller's budgets is refused whole.

| Bound | Where | Effect of exceeding it |
|---|---|---|
| place-use, event, capture, resolution and loan rows | the caller's budget, during decode | ingest returns an error |
| bodies | the caller's budget | ingest returns an error |
| payload bytes and source bytes | the caller's budget, before hashing | ingest returns an error |
| field-path depth, 8 steps (`MAX_PATH`) | the wire format | the driver leaves the row out and counts it as excluded |
| guard size, 1024 nodes | the authorization refinement | the guard is not compared; the finding stays |

`a_budget_one_row_too_small_refuses_the_file` sets each budget one below
what the scale file holds and requires a refusal, then requires the exact
sizes to be accepted.

The 33-step field read is the path-depth bound in action. The driver
publishes no row for it, so
`a_path_deeper_than_the_wire_carries_has_no_fact_and_changes_nothing`
finds no fact there and requires the refined result to equal the
unrefined one. A missing fact never removes a finding.

`UseWireLimits::local_test()` is a small budget meant for tests. It
admits the scale file. A caller that ingests files from elsewhere should
set its own budget from the largest file it is prepared to accept.

## Determinism

`two_runs_give_equal_results` ingests the file twice and joins twice and
requires equal results.

## What was not measured

- **The driver.** Publishing the scale file took about 30 s of wall time
  on the loaded machine. The driver was not benchmarked or profiled, so
  where that time goes is not known.
- **Memory.** Peak memory of ingest and the joins was not profiled. The
  fact file is 224 KiB and the decoded rows are of the same order.
- **Larger files.** One file of 123 bodies was measured. Scaling with
  file size was not characterised.
- **Many files.** [`FactStore`](README.md#holding-facts-for-many-files)
  was not benchmarked at scale.
