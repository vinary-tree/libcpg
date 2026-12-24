# Which analyses compiler facts can sharpen

This page is the decision record for how compiler-derived Rust facts
([overview](README.md)) relate to libcpg's existing analyses. It answers, for
each analysis, three questions: which fact family could change its result,
whether that family exists yet, and what a user would see change.

The machine-readable form is [`consumer-map.toml`](consumer-map.toml). A test
(`consumer_map_names_resolve`) checks that every analysis it names is a public
libcpg item, so the map cannot drift from the code silently.

## Terms

- **Fact family**: one kind of compiler fact the driver publishes. Three
  exist: **site** facts (a use of a local is a Copy or a Move), **control**
  facts (basic blocks and how each ends), and **place-use** facts (a use
  through a field path, and borrows).
- **Consumer**: an existing analysis whose result a fact family can change.
- **Sharpen**: remove a finding the compiler contradicts, or replace an
  assumption with an observed fact. A consumer never gains authority beyond
  the one compilation the facts describe.

## Status of each consumer

| Analysis | Fact family | Status | Observable change |
|---|---|---|---|
| `place_capability_graph` | site Copy/Move, field Copy | implemented (`rustfacts::place_capability_graph_with_all_facts`) | a move assumed for lack of type evidence is removed when the compiler copied the operand |
| `borrow_check` | site Copy/Move, field Copy, loans | implemented (`rustfacts::borrow_check_with_loan_facts`) | a qualified use-after-move finding resting only on such a move disappears; a use-after-move finding disappears when its move is a method call that only borrowed its receiver; a conflicting-borrow finding disappears when the earlier borrow is over where the later one is taken, or when the two borrows take different fields |
| `analyze_effects` | trait resolution; control: unwind action | implemented (`rustfacts::analyze_effects_with_facts`); unwind facts available (`rustfacts::control_summary`) | effect summaries are solved over the calls the compiler resolved: a recursion invented by a shared method name disappears, a call out of the file makes its callers impure, and a recursion through a trait method is found. Separately, whether any terminator of a function can unwind in this build |
| `analyze_exception_flow` | control: unwind action per call | facts available (`rustfacts::join_calls`) | whether a panic in a callee enters cleanup, leaves the caller, or aborts |
| `resolve_calls` | control: call class; trait resolution | implemented (`rustfacts::call_overrides`) | each call the compiler resolved gets its callee as a per-call override, with the call-graph edges that disappear and appear; the graph is not changed |
| `devirtualize` | trait resolution | available (`rustfacts::join_call_resolutions`) | a trait-method call resolves to the implementation the compiler selected; a `dyn` or generic call gets its candidate implementations and whether the list is complete for this build |
| `analyze_missing_authz` | trait resolution | implemented (`rustfacts::refine_authz_with_resolutions`) | a missing-check finding is set aside when its site lies on the true branch of a condition that has exactly the shape of the guard its peers carry once each resolved call is named by its definition, for example the same method called through another receiver; a negated, weakened, discarded or different check, and a site on the `else` branch, stay reported |
| `analyze_resource_leaks` | drop and storage | available (`rustfacts::join_variable_lifetimes`) | a leak finding on a value dropped on every path is refuted |
| `check_typestate` | drop and storage | available (`rustfacts::join_variable_lifetimes`) | end-of-life transitions use compiler drop points |
| `communication_deadlocks` | trait resolution, drop and storage | negative: reports nothing on Rust | none today; see [Analyses with nothing to refine on Rust](#analyses-with-nothing-to-refine-on-rust) |
| `may_happen_in_parallel` | coroutine: suspension points | negative: reports nothing on Rust | none today; see the same section |
| `atomicity_candidates` | coroutine, drop and storage, loans | negative: reports nothing on Rust | none today; see the same section. The facts themselves are joined (`rustfacts::join_stored_variables`, `rustfacts::variables_in_scope_across_suspensions`) |

"Facts available" means libcpg ingests and joins the facts, and a caller can
read them next to the analysis result, but the analysis itself does not yet
take them as input.

## Rules every consumer follows

These restate, for all consumers, what the first two already implement and
prove:

1. **Identity first.** Facts are used only for the exact source text they
   were compiled from. Otherwise the consumer returns its source-only result.
2. **Exact pairing.** A fact reaches an analysis only through a join that
   pairs it with a graph node by exact, two-sided-unique byte range.
3. **Removal needs a matching fact.** A finding is removed only when a
   matched fact contradicts the assumption it rests on.
4. **Addition is labelled.** A result that exists only because of a fact is
   reported as compiler-derived for that build.
5. **Missing means unchanged.** An absent, unmatched, ambiguous or stale fact
   changes nothing.
6. **Nothing is written back.** A refined result is tagged with its
   compilation and is not stored in the graph.

## Analyses with nothing to refine on Rust

Three concurrency analyses were listed earlier as consumers of call
resolution and suspension facts: `communication_deadlocks`,
`may_happen_in_parallel` and `atomicity_candidates`. They are recorded as
**negative**, because on a graph built from Rust source they report
nothing at all, so there is no finding for a compiler fact to remove.

The cause is in how these analyses find their inputs. They do not look at
names. They read two labels on graph nodes: a **lock label** (this call
acquires or releases a lock) and a **message label** (this node sends,
receives or spawns). Only the Rholang frontend sets message labels, and no
frontend sets lock labels; design record
[0037](../../design/0037-typed-deadlock-witnesses.md) rejects labelling
locks by name and leaves it to an adapter that knows the API. The test
`the_concurrency_analyses_report_nothing_on_rust` builds a Rust file with
a real lock-order inversion, a spawned thread and a lock taken in an async
body, and all three analyses return an empty result.

Two consequences:

- A user method merely named `lock` cannot produce a false lock-order
  edge, so there is no such false positive to remove.
- The real inversion in that file is not reported either. That is a gap
  in the Rust frontend, not in the facts.

What the facts offer an adapter that sets those labels:

| Need of the adapter | Fact that answers it |
|---|---|
| is this `lock` call a user method written in this file | `ResolutionJoin`: the call's target is a node of the file |
| do two calls reach the same definition | equal resolved definition hashes |
| where does a guard's life end | the variable's drop points (`join_variable_lifetimes`) |
| where can an async body be interleaved | suspension points (`join_suspensions`) |

One limit applies to the first row. A fact identifies a definition by a
hash and by whether it is written in the file. It carries no name or
path, so it cannot say that a definition outside the file is
`std::sync::Mutex::lock`.

## Recursive queries without a pushdown system

A planned consumer was to pass compiler-resolved calls to a weighted
pushdown system (WPDS), a model of a program with a call stack in which
reachability is computed by saturating an automaton over stack contents
(Reps, Schwoon, Jha and Melski, 2005,
[doi:10.1016/j.scico.2005.02.009](https://doi.org/10.1016/j.scico.2005.02.009)).
That plan was replaced, for two reasons.

- **There is no such interface.** libcpg contains no pushdown-system
  code, and at the pinned revision of `lling-llang` the `pushdown` module
  is a weighted pushdown automaton that recognises an input string. It has
  no saturation procedure.
- **None is needed.** libcpg's summary solver is the procedure-summary
  form of IFDS (Reps, Horwitz and Sagiv, 1995,
  [doi:10.1145/199448.199462](https://doi.org/10.1145/199448.199462)),
  and IFDS is the instance of a WPDS whose weights are distributive
  functions. It already answers recursive questions over matched calls
  and returns. A WPDS would add queries restricted to a set of call
  stacks, and no libcpg analysis asks one.

What the solver lacked was the right call graph. It read each call's
target from the graph, resolved by name, which on Rust invents recursions
and misses others. `rustfacts::call_overrides` now gives it the
compiler's resolution per call, and
`rustfacts::analyze_effects_with_facts` is the first analysis solved over
it ([summaries over the compiler-resolved call graph](README.md#summaries-over-the-compiler-resolved-call-graph)).
The override map works with any summary domain through
`solve_summaries_with_overrides`.

## Families the driver does not produce yet

The driver today reports uses of locals and of field paths, source-level
borrows, and the control skeleton. Borrow rows say how each method call
takes its receiver (`UseJoin::receiver_mode_at`). The same file gives each variable's storage
and drop points (`join_variable_lifetimes`), before drop elaboration, what
each closure captures and how (`join_captures`), and where async bodies
may suspend (`join_suspensions`). It also says which definition each call
reaches (`join_call_resolutions`) and whether each variable's type is
`Copy`, `Send` and `Sync` and needs dropping (`join_local_types`);
`not_send_across_suspensions` combines the last two.

Loan facts give the extent over which each borrow is live
(`join_loans`); their consumer is the conflicting-borrow half of
`borrow_check` (`borrow_check_with_loan_facts`). The same compiler phase
gives the variables an async body stores across each suspension
(`join_stored_variables`), which is the compiler's own list;
`variables_in_scope_across_suspensions` remains as the upper bound that
needs no borrow checking. `not_send_stored_across_suspensions` reports the
stored variables that are not `Send`, and `cancellation_drops` reports the
stored variables that are dropped when the body is cancelled at each
await. The latter is a query of its own: no existing analysis reports
cancellation points on Rust, so it refines none.

Not produced: regions and outlives constraints themselves, the set of
live statements of a loan (only its enclosing range), and facts for
borrows inside macro expansions.
