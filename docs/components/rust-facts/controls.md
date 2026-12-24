# Differential controls for the Rust compiler facts

The compiler facts of [`libcpg::rustfacts`](README.md) come from one
program: the pinned driver under `rust-facts/driver`. Its formal models
say how libcpg treats a fact once it has one. They cannot say that the
fact is right. A **differential control** asks a second, independent tool
the same question about the same source and compares the answers.

This page defines the controls, how each row is classified, what was
found, and what the controls do not cover.

## Terms

| Term | Meaning |
|---|---|
| fact | one row the driver published about a source file, such as "this expression is moved" |
| fixture | a committed Rust source file together with the fact file the driver published for it |
| control | one comparison of a fact family with an independent tool, on one fixture |
| table | the committed tab-separated file of a control; one row per compared item |
| facts side | the first columns of a table, derived from the fact file by a libcpg test |
| tool side | the last columns of a table, derived from the tool by a script |
| class | the outcome of one row: agreement, explained, unsupported or disagreement |

## How a control works

![The libcpg test writes what the facts say into the first columns of a committed table; the script asks a tool the same question and writes the last columns and a class; a disagreement fails the control; a manifest counts the classes](../../diagrams/rust-facts-controls.svg)

The table is where the two sides meet. Neither side reads the other's
code:

- `cargo test --features rust-facts,lang-rust --lib rustfacts::controls_tests`
  ingests each committed fact file, derives the facts side, and fails if
  it differs from the table. It needs no external tool, so it runs in
  the ordinary test suite.
- `scripts/rust_facts_controls.py all` runs each tool, derives the tool
  side, and fails if it differs from the table or if any row is a
  disagreement. A tool that is not installed is reported as `SKIPPED`.

`LIBCPG_BLESS_CONTROLS=1` on the test, and `--bless` on the script,
rewrite their own columns instead of checking them. They are for
regenerating a table after a fixture changes; the diff is then reviewed
like any other.

## How a row is classified

Write `$`f`$` for what the facts say about a row and `$`t`$` for what the
tool says. Each control fixes a relation `$`\mathrm{same}(f, t)`$` (for
example, equal target names) and a set of stated reasons for which a
difference is not an error.

```math
\mathrm{class}(f, t) =
\begin{cases}
\text{unsupported} & \text{the tool gives no answer for the row} \\
\text{agreement} & \mathrm{same}(f, t) \\
\text{explained} & \lnot\,\mathrm{same}(f, t) \text{ and a stated reason applies} \\
\text{disagreement} & \text{otherwise}
\end{cases}
```

Only `disagreement` fails a control. An `explained` row always carries
its reason in the table, after a colon, so a reader can judge it. The
manifest `tests/fixtures/rust-facts/controls/manifest.tsv` records, per
control, the fixture, the fact file, the tool and its version, and the
count of each class; the test
`the_manifest_lists_every_control_and_counts_its_table` keeps those
counts equal to the tables and refuses any row without one of the three
passing classes.

## The controls

| Control | Fact family | Tool | Fixture | Rows | Agreement | Explained | Unsupported |
|---|---|---|---|---|---|---|---|
| `rustc-transfers` | field and element copies and moves | rustc's borrow checker, 1.97.0-nightly (2026-04-20) | `place_use.rs` | 11 | 7 | 0 | 4 |
| `codeql-call-targets` | call resolution | CodeQL CLI 2.26.4, `codeql/rust-all` 0.2.20 | `resolution.rs` | 38 | 23 | 15 | 0 |
| `prusti-authz` | authorization refinement | Prusti 0.2.2 | `authz.rs` | 26 | 23 | 2 | 1 |
| `runtime-cancellation` | drops at a cancelled await | the fixture, run by the test and again under Miri (rustc 1.100.0-nightly, 2026-09-02) | `cancellation_runtime.rs` | 3 | 3 | 0 | 0 |

No row of any control is a disagreement.

### Copies and moves, confirmed by the borrow checker

The driver runs on the pinned `nightly-2026-09-03`. The control uses a
different compiler build and a different part of it: the borrow checker's
own error reporting.

For each fact that says a place written in the source is copied or
moved, the script replaces that expression `E` with

```rust
{ let probe_taken = E; let _probe_again = &E; probe_taken }
```

and compiles the result. The block takes `E` exactly as the original
code did and then uses it again.

- If the facts say **move**, the compiler must reject the probe with
  error E0382 (use of a moved value) and nothing else.
- If the facts say **copy**, the probe must compile.

Seven rows agree: `pair.left` and `values[position]` are copies; the
field moves `pair.right`, `names.first` and `names.last` are moves. Four
rows are `unsupported`: the fact is on a variable bound by a pattern
(`Shape::Square(side)`), and a pattern cannot be replaced by a block.

`scripts/rust_facts_controls.py --self-test rustc` shows the control can
fail: it calls the copy `pair.left` a move in a copy of the table, and
requires the borrow checker to contradict it. The probe compiles, the
row is classed `disagreement`, and the self-test passes only then.

The compiler also moves temporaries, such as the result of `a + b`.
Those are not places a program can name twice, so the test leaves them
out of the table.

### Call targets, compared with CodeQL

For each call, the facts side is the name of the one definition reached
when the compiler resolved the call exactly and the definition is in the
file. The tool side is the name of CodeQL's static call target at the
same source range. CodeQL reports the last character of a range where
the facts report one past it, and omits the parentheses of `(a + b)`;
the script adjusts for both.

| Facts | CodeQL | Class | Rows |
|---|---|---|---|
| a name | the same name | agreement | 18 |
| no single definition (a `dyn`, generic or indirect call) | no target | agreement | 5 |
| no single definition | the declared trait method | explained: CodeQL names the declaration, the facts carry candidates instead | 8 |
| a definition outside the file | anything | explained: the facts carry no name for it | 4 |
| a closure | no target | explained: a closure has no name | 1 |
| a name | no target | explained: CodeQL resolves none (an overloaded `+` and the method called on its result) | 2 |

No exactly resolved call has a different name on the two sides.

`--self-test codeql` plants a wrong target: the call `double(..)`, which
the facts resolve to `double`, is given the name `side`, another
function of the fixture. CodeQL answers `double`, the row is classed
`disagreement`, and the self-test passes only then.

### The authorization refinement, checked by Prusti

[The authorization refinement](README.md#an-authorization-check-reached-through-another-receiver)
sets a missing-check finding aside when it can prove the site is guarded
by the same check as its peers. The claim to control is: **where libcpg
sets a finding aside, the check really holds when the deletion runs.**

The script turns the fixture into a Prusti program. `authorize` becomes a
pure function whose body the verifier does not see, so nothing follows
from what the fixture's `authorize` happens to compute. Before each
`db.delete(..)` it asserts that the peers' check holds for the user the
caller passed:

```rust
let caller_user = user;                               // at function entry
prusti_assert!(self.policy.authorize(caller_user));   // before the deletion
```

A function without a `user` parameter asserts `false` there.

| libcpg | Prusti | Class | Functions |
|---|---|---|---|
| not reported | proved | agreement | the ten plainly guarded peers |
| set aside | proved | agreement | `fifth` |
| kept | refuted | agreement | twelve |
| kept | proved | explained: libcpg keeps a finding whose guard it cannot compare | `thirteenth`, `fourteenth` |
| kept | unsupported | unsupported: this Prusti version cannot encode closures | `twentieth` |

A finding set aside but refuted would be a disagreement; there is none,
and the libcpg test requires every set-aside row to be `proved`. The two
explained rows are correctly guarded functions (a receiver that is
itself a call, and an early return) that libcpg still reports. That is
the safe direction: the refinement gives up, it does not hide a finding.

The script also runs a **mutant**: it negates the guard of `fifth` and
requires Prusti to refute it. This shows the proof of `fifth` depends on
the guard and is not vacuous.

`--self-test prusti` plants the error the control exists to catch: the
unguarded `sixth` is claimed to have been set aside. Prusti refutes it,
the row is classed `disagreement`, and the self-test passes only then.

### Cancellation drops, run for real

[`cancellation_drops`](README.md#closures-and-async-bodies) says which
variables are dropped if a future is cancelled at a given `.await`. The
fixture `cancellation_runtime.rs` makes that observable: each `Guard(n)`
sets bit `$`n`$` of a counter when it is dropped, and `Pause` is a future
that suspends once.

The test compiles the fixture into itself, polls
`checkpoint(Guard(0), 7)` until it is suspended at an await, drops it,
and reads the counter.

| Cancelled at | Facts say dropped | Guards whose destructor ran |
|---|---|---|
| the first await | `text`, `guard` | bits 0 and 1 |
| the second await | `text` | bit 0 |
| the await of `plain`, which keeps only integers | nothing | none |

`scratch` (bit 2) is dropped before the first await in both runs, and is
not counted: only what the cancellation itself drops is compared.

The same three cancellations are run a second time under **Miri**, an
interpreter for Rust that also stops at undefined behaviour. The script
builds a standalone program from the fixture and
`controls/cancellation_runtime_main.rs`, runs
`cargo +nightly miri run`, and compares the masks it prints with the
`miri-cancellation.tsv` table, whose facts column the libcpg test
derives. Miri reports no undefined behaviour and the same three masks.
The program is standalone because Miri cannot run libcpg's own test
binary, which links tree-sitter's C code.

`--self-test miri` claims that the first cancellation also drops
`scratch` (mask `111`); Miri's run shows `011`, and the row is classed
`disagreement`.

## What the controls do not cover

- **Each control is one fixture.** They show the facts are right on
  these sources, with these tool versions. They are not a proof about
  the driver.
- **Storage ranges, loans, captures and variable types have no
  control.** No installed tool reports the same information in a form
  that can be compared. They are covered by the driver's own tests and
  by the joins' refusal rules.
- **cargo-geiger** (installed, 0.14.0) counts `unsafe` code. No fact
  family reports unsafety, so there is nothing to compare.
- **Sanitizers** were not run. The runtime fixture has no `unsafe` code
  and no threads, so AddressSanitizer and ThreadSanitizer have nothing
  to observe beyond what Miri already checks.
- **A run that passes shows no absence.** Miri and the test execute
  three cancellations of one function.
- **Pattern bindings and closures** are the rows the tools could not
  answer; they are marked `unsupported` and are not evidence either way.
- **The tool side is not part of `scripts/verify.sh`.** It needs CodeQL,
  its Rust pack, Prusti and a nightly toolchain with Miri. The facts side and the runtime control are.

## Running them

```sh
# The facts side and the runtime control (no external tool):
cargo test --locked --features rust-facts,lang-rust --lib rustfacts::controls_tests

# Show that a control fails on a planted wrong fact:
python3 scripts/rust_facts_controls.py --self-test all

# The tool side; a missing tool is reported as SKIPPED:
python3 scripts/rust_facts_controls.py all
python3 scripts/rust_facts_controls.py prusti      # or rustc, codeql, miri
```

The CodeQL query and its pinned pack are in
`tests/fixtures/rust-facts/controls/codeql/`; run `codeql pack install`
there once to fetch `codeql/rust-all` 0.2.20, the version built for CLI
2.26.4. Scratch output goes to `target/verification/rust-facts-controls`.

## References

- Astrauskas, Müller, Poli, Summers. "Leveraging Rust types for modular
  specification and verification" (the Prusti verifier). *Proceedings of
  the ACM on Programming Languages* 3 (OOPSLA), 2019.
  [doi:10.1145/3360573](https://doi.org/10.1145/3360573)
- Avgustinov, de Moor, Jones, Schäfer. "QL: Object-oriented Queries on
  Relational Data" (the query language of CodeQL). *ECOOP 2016*.
  [doi:10.4230/LIPIcs.ECOOP.2016.2](https://doi.org/10.4230/LIPIcs.ECOOP.2016.2)
- McKeeman. "Differential Testing for Software". *Digital Technical
  Journal* 10(1), 1998, pp. 100–107 (the method of comparing independent
  implementations).
