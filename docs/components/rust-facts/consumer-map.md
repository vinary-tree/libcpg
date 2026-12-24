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
| `borrow_check` | site Copy/Move, field Copy | implemented (`rustfacts::borrow_check_with_all_facts`) | a qualified use-after-move finding resting only on such a move disappears |
| `analyze_effects` | control: unwind action | facts available (`rustfacts::control_summary`) | whether any terminator of a function can unwind in this build, including compiler-inserted assertions |
| `analyze_exception_flow` | control: unwind action per call | facts available (`rustfacts::join_calls`) | whether a panic in a callee enters cleanup, leaves the caller, or aborts |
| `resolve_calls` | control: call class | facts available (`rustfacts::join_calls`) | a call is known to be declared or indirect |
| `devirtualize` | trait resolution | needs a new family | a trait-method call resolves to the implementation the compiler chose |
| `analyze_missing_authz` | trait resolution | needs a new family | an authorization check behind a trait method stops being unresolved |
| `analyze_resource_leaks` | drop and storage | available (`rustfacts::join_variable_lifetimes`) | a leak finding on a value dropped on every path is refuted |
| `check_typestate` | drop and storage | available (`rustfacts::join_variable_lifetimes`) | end-of-life transitions use compiler drop points |
| `communication_deadlocks` | trait resolution, drop and storage | needs new families | a user method named `lock` is not a lock; a guard ends at its drop point |
| `may_happen_in_parallel` | coroutine | needs a new family | suspension points come from compiler yield terminators |
| `atomicity_candidates` | coroutine, drop and storage | needs new families | a guard held across a suspension point is reported |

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

## Families the driver does not produce yet

The driver today reports uses of locals and of field paths, source-level
borrows, and the control skeleton. Borrow rows carry no lifetimes, so they
remove no finding yet; they do say how each method call takes its receiver
(`UseJoin::receiver_mode_at`). The same file gives each variable's storage
and drop points (`join_variable_lifetimes`), before drop elaboration.
Two groups of analyses wait on families that need new driver work:

- **Trait resolution** (resolved callee, `Copy`/`Drop` decisions): sharpens
  call resolution and everything built on it.
- **Coroutine** (captures and suspension points): sharpens async reasoning.

Borrow and region facts (loans and their extents) are a fourth family; their
consumer is the conflicting-borrow half of `borrow_check`.
