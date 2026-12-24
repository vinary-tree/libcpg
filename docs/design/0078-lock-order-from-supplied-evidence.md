# ADR-0078: Let the lock-order analysis take its evidence from outside the graph

- **Status:** Accepted
- **Date:** 2026-12-24
- **Scope:** feature-free `analysis::concurrency::deadlock`
- **Amends:** [ADR-0037](0037-typed-deadlock-witnesses.md), decisions 1 and 2

## Context

A **lock-order deadlock candidate** is a cycle in the graph whose vertices
are locks and whose edges say "this lock is acquired while that one is
held". ADR-0037 builds that graph from two things read off the code
property graph: a `LockKind` label on a call node, and the `Variable` node
the first identifier under that call resolves to, which names the lock.

That is enough when a frontend can label calls and when a lock is a
variable. It is not enough for Rust:

- No Rust frontend sets `LockKind`, and ADR-0037 rightly forbids labelling
  by the method name `lock`. Which definition a call reaches is known to
  the compiler, not to the syntax.
- A lock is often a field. For `self.a.lock()` and `self.b.lock()` the
  first identifier under each call is `self`, so both would be the same
  lock, and an inversion between `a` and `b` would be missed.
- A lock guard is released when it goes out of scope or is passed to
  `drop`, not by a call that can be labelled `Release`.

An adapter that has compiler facts knows all three: the callee, the lock's
declaration, and where the guard's life ends. It had no way to hand them
to the analysis except by writing labels into a copy of the graph, which
cannot express the second and third points.

## Decision

1. Separate the lock-order analysis into evidence and solver. The evidence
   is `LockEvidence`: for each process, an ordered list of `LockStep`
   values (`Acquire` a lock in a mode at a site, `Release` a lock or an
   unidentified one, `Call` another process).
2. `lock_order_deadlocks(&LockEvidence)` is the solver. It is the code
   that `communication_deadlocks` ran before, unchanged in behaviour:
   reachable-acquisition summaries to a fixed point, edges from held to
   acquired locks, the shared strongly-connected-component engine, and
   suppression of components supported only by shared acquisitions.
3. `communication_deadlocks` builds `LockEvidence` from graph labels and
   calls the solver. Its results are the same as before.
4. A lock is identified by a **declaration node** chosen by whoever builds
   the evidence: a `Variable` for labels (ADR-0037 decision 2), and for an
   adapter any node that is the same for every acquisition of that lock,
   such as the node of a `static` or of a struct field. Identity is never
   spelling equality.
5. An adapter supplies steps in the order the process performs them. The
   solver does not reorder them.
6. Nothing is written to the graph, as before.

## Consequences

### Positive

- A language adapter can report lock-order candidates without labels and
  without changing the graph.
- Field-level lock identity and scope-based release become expressible.
- One solver serves labels and adapters, so they cannot drift apart.

### Trade-offs

- The adapter owns the correctness of lock identity and of step order.
  The solver cannot check either.
- A lock identified by a struct field is a class of locks: two values of
  the struct are not told apart. This is the usual lock-class
  approximation.

### Rejected alternatives

- **Write `LockKind` labels into a copy of the graph.** Copies the graph,
  and cannot express field identity or scope-based release.
- **Add a resolver callback to `communication_deadlocks`.** The analysis
  would still derive order and release from node order and labels.
- **Add lock-order edges to the graph.** Rejected in ADR-0037 for reasons
  that still hold.

## Verification

- The existing lock-order tests pass unchanged.
- `graph_evidence_gives_the_same_findings` compares hand-written steps
  with the labelled graph.
- `evidence_supplied_by_the_caller_orders_locks_like_labels_do` covers an
  inversion, shared acquisitions, a release, an unidentified release, an
  acquisition through a call, and re-acquisition.
- `every_reported_lock_cycle_is_a_cycle_of_witnessed_edges_with_an_exclusive_one`
  generates random evidence and checks that each finding is strongly
  connected along its witnesses, has an exclusive acquisition, and does
  not depend on the order processes were entered.

## References

1. Blackshear, S., Gorogiannis, N., O'Hearn, P. W., Sergey, I. (2018).
   *RacerD: Compositional Static Race Detection.* DOI:
   [10.1145/3276514](https://doi.org/10.1145/3276514).
