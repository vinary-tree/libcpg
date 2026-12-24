# Rust compiler-fact fixtures

`copy_move.complete` is a fact file published by the pinned driver
(`rust-facts/driver-cli`, toolchain `nightly-2026-09-03`) for `copy_move.rs`.
`worker.sha256` is the SHA-256 of the driver executable that published it; the
receipt inside the fact file names the same digest.

The driver records the canonical absolute path of the file it compiled as the
source label. For this fixture the label is
`/var/tmp/libcpg-rf-receipt/fixture/copy_move.rs`, and tests pass that label
when they ingest the file.

To regenerate, build `rust-facts/driver-cli` on the pinned toolchain, copy
`copy_move.rs` to the path above, run the executable with
`--publish SOURCE.rs PRIVATE_OUTPUT_DIR` under the service profile described in
`rust-facts/driver/README.md`, and record the SHA-256 of the executable.

`control_flow.control.complete` is the control-profile fact file for
`control_flow.rs`, published by the same driver executable with
`--publish-control`. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/control_flow.rs`.

`place_use.use.complete` is the place-use fact file for `place_use.rs`,
published with `--publish-use`; it holds place uses, storage and drop
events, closure captures and suspension points. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/place_use.rs`.

`resolution.use.complete` is the place-use fact file for `resolution.rs`,
also published with `--publish-use`. Its source exercises every way a call
is resolved (inherent and trait methods, a provided method, `dyn` and
generic receivers, a blanket `impl`, an overloaded operator, an implicit
dereference, a closure call, a function pointer) and variables of types
with different marker traits. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/resolution.rs`.

`loans.use.complete` is the place-use fact file for `loans.rs`, also
published with `--publish-use`. Its source exercises where borrows end: a
borrow that ends at its last use, a reborrow, a two-phase receiver borrow,
borrows of two fields, borrows around a loop, a reassigned reference, a
returned reference, a closure capture, an early return, and references and
values kept across an `.await`. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/loans.rs`.

`reconcile.use.complete` is the place-use fact file for `reconcile.rs`,
also published with `--publish-use`. Its source mixes code the graph
represents with code it does not: arguments of `vec!` and `assert!`
(including a closure and an `.await` written inside them), a `for` loop,
the `?` operator, closures, an `async` block and awaits. Its recorded label
is `/var/tmp/libcpg-rf-receipt/fixture/reconcile.rs`.

`cancellation.use.complete` is the place-use fact file for
`cancellation.rs`, also published with `--publish-use`. Its async bodies
give up a guard and a string before an await, keep a value of a type
parameter across one, and keep only integers across another. Its recorded
label is `/var/tmp/libcpg-rf-receipt/fixture/cancellation.rs`.

`authz.use.complete` is the place-use fact file for `authz.rs`, also
published with `--publish-use`. Twenty-six functions delete a row: ten
guard the deletion with `policy.authorize(user)` and one with the same
method reached as `self.policy.authorize(user)`. The other fifteen each
differ in one way: no guard, a negated check, a discarded answer, a
second condition joined with `||`, the `else` branch, a constant
argument, a literal argument, a receiver that is a call, an early
return, a shadowed user, a reassigned user, a check of the row id, and
`user` rebound by a tuple pattern, by an `if let`, and by a closure
parameter. Its
recorded label is `/var/tmp/libcpg-rf-receipt/fixture/authz.rs`.

`cancellation_runtime.use.complete` is the place-use fact file for
`cancellation_runtime.rs`, also published with `--publish-use`. The
source is the cancellation fixture made observable: each guard records
its own drop in a counter and `Pause` is a future that suspends once, so
a test can compile it in, cancel it at an await and see what was
dropped. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/cancellation_runtime.rs`.

`scale.use.complete` is the place-use fact file for `scale.rs`, also
published with `--publish-use`. The source is generated: a field read
through 32 nested structs, 32 nested `if` statements, and 120 functions
that each copy one field and move another. It is the input of the scale
tests and of `benches/rust_facts.rs`. Its recorded label is
`/var/tmp/libcpg-rf-receipt/fixture/scale.rs`.

`callgraph.use.complete` is the place-use fact file for `callgraph.rs`,
also published with `--publish-use`. Its calls are read differently by
name and by the compiler: a method named like the only function of that
name, a trait method with two implementations, a mutual recursion through
one of them, a direct recursion, and a call through a trait object. Its
recorded label is `/var/tmp/libcpg-rf-receipt/fixture/callgraph.rs`.

`locks.use.complete` is the place-use fact file for `locks.rs`, also
published with `--publish-use`. Its source takes standard-library locks:
two `static` mutexes in opposite orders in two functions, two mutex
fields in opposite orders in two methods, two reader-writer locks read in
opposite orders, a guard dropped before the next lock is taken, an early
return under a guard, a temporary guard, a writer bound by `if let`,
`try_lock`, a user method named `lock`, a lock that arrives as a
parameter, and a guard kept and not kept across an `.await`. Its recorded
label is `/var/tmp/libcpg-rf-receipt/fixture/locks.rs`.
`rust-facts/driver/tests/fixtures/locks.rs` is a copy of the source for
the driver's own tests.

All twelve fact files were published by one driver executable, whose SHA-256
is `worker.sha256`. A change to the driver changes that executable, so all
twelve are published again together.

`before-locks/callgraph.use.complete` is the fact file for `callgraph.rs`
as an earlier driver published it, before lock facts existed, with that
driver's digest in `before-locks/worker.sha256`. It is kept to test that a
file of the earlier format is still accepted and reports no locks.

`controls/` holds the differential controls: one table per control, a
manifest, and the CodeQL query. See
`docs/components/rust-facts/controls.md`.
