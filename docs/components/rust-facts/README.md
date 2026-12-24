# Compiler-derived Rust facts

`libcpg::rustfacts` (Cargo feature `rust-facts`) lets an analysis use facts
that only the Rust compiler knows. This first capability answers one
question: at a given use of a local variable, did the compiler **copy** the
value or **move** it? libcpg uses the answer to remove false
use-after-move findings from its ownership check.

![A fact file is ingested, joined to the graph by exact byte range, and used to refine the place-capability graph for one compilation.](../../diagrams/rust-facts-refinement-pipeline.svg)

## The problem

libcpg builds a Code Property Graph (CPG) from a tree-sitter parse. A parse
shows syntax, not types. Consider:

```rust
pub fn copy_then_reuse(distance: Meters) -> u32 {
    let first = distance;
    let second = distance;
    first.0 + second.0
}
```

Whether the second use of `distance` is an error depends on whether `Meters`
implements `Copy`, which is decided by trait resolution. The place-capability
analysis ([component reference](../graph/place-capability-analysis.md)) cannot
see that, so it assumes each use is a move, records an
`UnknownCopySemantics` issue, and reports a use-after-move finding marked
`qualified` (meaning: this finding rests on missing type evidence).

The compiler knows the answer. The pinned driver under `rust-facts/driver`
reads it from the compiler's Mid-level Intermediate Representation (MIR) and
publishes it as a **fact file**.

## Terms

- **Fact file**: one file published by the driver for one compilation. It is
  a 144-byte producer receipt followed by canonical wire bytes; see the
  [receipt specification](../../../rust-facts/wire/docs/receipt.md) and the
  [wire format](../../../rust-facts/wire/README.md).
- **Site fact**: one row of a fact file: a use of a local at a source byte
  range, classified Copy or Move.
- **Compilation unit**: one compiler invocation over one exact source text
  with pinned compiler, target and arguments. `FactUnit` carries its identity.
- **Operand node**: the CPG node for the expression that is copied or moved.
- **Place-capability graph (PCG)**: the per-function move, borrow and
  reborrow relations reconstructed by `place_capability_graph`.
- **Source-only**: computed from the CPG alone, without compiler facts.

## Three steps, each of which can refuse

| Step | Function | Accepts when | Otherwise |
|---|---|---|---|
| Ingest | `ingest_published` | the receipt binds the file to the caller's source bytes and expected driver digest; the wire rows decode canonically against the same bytes; every row is a Copy or Move at a non-empty range inside the source | a typed `RustFactError`, and no facts |
| Join | `join_sites` | the graph carries exactly the source text the facts describe | a typed `JoinRefusal`, and no pairing |
| Refine | `place_capability_graph_with_facts`, `borrow_check_with_facts` | the join was computed for the source text the graph carries | a typed `JoinRefusal`, and no result |

libcpg never runs or links the compiler. The caller runs the driver and
passes in three byte strings: the fact file, the source text, and the SHA-256
digest of the driver executable it ran.

### Ingestion

`RustFacts` has private fields and one constructor, so holding a value proves
the three ingestion checks passed. Write `$`r`$` for "the receipt is
accepted", `$`d`$` for "the rows decode", and `$`S`$` for the decoded rows.
With `$`n`$` the source length in bytes, a row `$`s`$` is admissible when

```math
\mathrm{rel}(s) \in \{\mathrm{Copy}, \mathrm{Move}\}
\;\wedge\; \mathrm{start}(s) < \mathrm{end}(s) \le n ,
```

and facts are returned exactly when
`$`r \wedge d \wedge \forall s \in S.\ \mathrm{admissible}(s)`$`.

### Join

A fact and an operand node are paired only by **exact byte range**, and only
when that range is unambiguous on both sides. Let `$`k(\cdot)`$` be the byte
range of a fact or node, `$`F`$` the facts and `$`N`$` the candidate nodes.
Fact `$`f`$` and node `$`v`$` are matched exactly when

```math
k(f) = k(v)
\;\wedge\; |\{f' \in F : k(f') = k(f)\}| = 1
\;\wedge\; |\{v' \in N : k(v') = k(f)\}| = 1
```

and the text under the range is a plain identifier. The candidate nodes are
the operands of the move relations in the source-only PCG, because those are
the uses a Copy fact can change.

The pairing algorithm sorts both sides by range and walks them together:

```text
match_by_unique_key(sites, nodes):
  ⟨order the positions of each side by key⟩
  for each run of equal keys among the sites:
    ⟨advance the node cursor to the first key not below this one⟩
    ⟨measure the run of that key among the nodes⟩
    if both runs have length 1: emit (site position, node position)
  return the pairs in site order
```

Its cost is `$`O((|F| + |N|) \log(|F| + |N|))`$` time and
`$`O(|F| + |N|)`$` space. Every unpaired fact is reported with a reason
(`DuplicateRange`, `NoOperand`, `AmbiguousOperand`, `NotAnIdentifier`) and
every unpaired candidate node is listed as source-only.

### Refinement

The refinement changes as little as possible:

- A **Copy** fact matched to the operand of a move relation removes that one
  relation.
- An `UnknownCopySemantics` issue is dropped only when a move it concerns was
  removed **and** no move it concerns is left.
- A **Move** fact changes nothing. It does not clear an issue and does not
  turn a qualified finding into an unqualified one.
- An absent, unmatched or stale fact changes nothing.
- Borrow and reborrow relations are never touched.

The findings are then recomputed with the unchanged rules of `borrow_check`.

`RefinedPcg` and `RefinedBorrowReport` carry the `FactUnit` they are valid
for. `RefinedPcg` does not expose its inner graph, so it cannot be passed to
`materialize_place_capability_overlay`: a refinement holds for one build and
must not be written into the graph, where it would outlive that build.

## Control-flow facts

The driver's second profile records the compiler's control-flow graph for
each function body: its **basic blocks** (straight-line runs of statements)
and each block's **terminator** (how the block ends: a call, a branch, a
return, an assertion). For each terminator it records what a panic does there
(the **unwind action**) and, for a call, how the callee is named (the **call
class**). A **cleanup block** is one reached only while unwinding.

These facts answer questions syntax cannot. In

```rust
fn helper(value: u32) -> u32 {
    value + 1
}
```

there is no call, yet the compiler inserts an overflow assertion that can
panic and unwind. Whether it does depends on the build.

The same three steps apply:

| Step | Function | Result |
|---|---|---|
| Ingest | `ingest_published_control` | `RustControlFacts`: per body, its root byte range, block counts and typed terminators; refused like `ingest_published` |
| Join | `join_bodies` | `BodyJoin`: a compiler body is paired with the graph's function node when both have exactly the same byte range and that range occurs once on each side |
| Summarize | `control_summary` | `FunctionControlSummary` for a matched function, tagged with the `FactUnit`; `None` for an unmatched one |
| Join calls | `join_calls` | `CallJoin`: a compiler call terminator is paired with the graph's call node under the same exact-range, once-on-each-side rule; `fact_at(call)` gives the call class and unwind action for that call |

A body's range is the span of its root scope, used only when the compiler
reports it as an exact span in the local source file. On the committed
fixture all three bodies have exactly the byte range of their function node.

`summarize_terminators` counts, for one body with terminators `$`T`$`:

```math
\begin{aligned}
\mathrm{cleanup} &= |\{t \in T : \mathrm{unwind}(t) = \mathrm{Cleanup}\}| \\
\mathrm{escaping} &= |\{t \in T : \mathrm{unwind}(t) = \mathrm{Continue} \;\vee\; \mathrm{kind}(t) = \mathrm{UnwindResume}\}| \\
\mathrm{may\_unwind} &\iff \mathrm{cleanup} + \mathrm{escaping} > 0
\end{aligned}
```

and the number of calls in each class (declared, indirect, unknown, not a
call), which add up to `$`|T|`$`. "Cannot unwind" is therefore a claim about
every terminator of the matched body in this build, and a function with no
matched body gets no summary instead of a default.

`join_calls` gives the same information per call. On the fixture,
`helper(base)` is a declared call and `callback(seed)` an indirect one; in
this build a panic in either callee unwinds into cleanup code. A call written
by a macro, or produced by lowering an operator, has no exact local span or
no call node and stays unpaired. The body and call joins are instances of the
pairing rule proved in `RustFactsSiteJoin.v`, with the byte range as the key.

On the fixture the summaries are: `helper` has no call and can unwind;
`branchy` has one declared call and twelve blocks; `calls_through` has one
indirect call.

## Field uses and borrows

The site facts describe a use of a whole local. Two things they do not
describe matter to ownership reasoning:

- **A use through a field path.** In `let count = pair.left;` the compiler
  copies one field and `pair` stays usable. Syntax cannot tell that from a
  move, so the syntactic graph records a move of `pair`.
- **A borrow.** `&text` and `&mut text` are visible in syntax, but the
  borrow a method call takes of its receiver (`text.len()`,
  `items.push(1)`) is not.

The driver's third profile, `--publish-use`, records both as **place-use
facts**: the byte range of the expression, the **access** (Copy, Move,
shared borrow, mutable borrow, or the **two-phase mutable borrow** of a
`&mut self` receiver), and the **path** from the local to the place. A path
step is a field, a dereference, an enum variant (`Some` in a `Some(x)`
pattern), an element at a run-time index (`values[i]`), an element at a
constant offset or a subslice (slice patterns). Index offsets and subslice
bounds are not recorded, so only field steps are ever treated as disjoint.

| Step | Function | Result |
|---|---|---|
| Ingest | `ingest_published_uses` | `RustUseFacts`, refused like the other profiles |
| Join | `join_place_uses` | `UseJoin`: each fact paired with the graph relation whose expression has exactly the same byte range, once on each side |
| Refine | `borrow_check_with_all_facts`, `place_capability_graph_with_all_facts` | the syntactic result with a move removed where the compiler copied a whole local or a field |

A place-use file extends a site file, so `ingest_published` reads the
whole-local rows from the same file, given limits that admit its extra
frames (the `uses.base` field of `UseWireLimits`).

### What is paired with what

| Compiler fact | Graph relation | Extra condition |
|---|---|---|
| Copy or Move through fields only | a syntactic move | the expression text is the local followed by exactly as many field names as the path has steps |
| shared borrow | a `&x` expression | |
| mutable borrow | a `&mut x` expression | |
| shared or two-phase borrow of a whole local whose text is an identifier | none | reported by `implicit_borrows()` as a receiver borrow |

The extra condition on transfers is what keeps the refinement sound. A
compiler row for `make(a).0` is a Copy through a field of a temporary; it has
the byte range of an expression but says nothing about `a`. Because that
text is not a local followed by field names, it is never paired. Facts that
pair with nothing (compiler temporaries, reborrows through a reference) are
listed by `compiler_only()`.

### What changes

```rust
pub struct Pair {
    pub left: u32,
    pub right: String,
}

pub fn field_copy_then_reuse(pair: Pair) -> usize {
    let count = pair.left;  // syntax: a move of `pair`
    let text = pair.right;  // syntax: use of `pair` after that move
    count as usize + text.len()
}
```

`borrow_check` reports one qualified use-after-move here.
`borrow_check_with_all_facts` reports none: the matched fact says
`pair.left` was copied, so the first move is removed. In `field_move`, where
the compiler moved the field, the move relation is unchanged.

### Moves of different fields

```rust
pub struct Names {
    pub first: String,
    pub last: String,
}

pub fn two_field_moves(names: Names) -> usize {
    let first = names.first; // syntax: a move of `names`
    let last = names.last;   // syntax: use of `names` after that move
    first.len() + last.len()
}
```

Both transfers are real moves, so no move can be removed from the graph.
The facts still settle it: the first moves the path `[Field 0]` and the
second uses the path `[Field 1]`, both from the same compiler local.

Two paths from one local are **disjoint** when, at the first position where
they differ, both steps are fields. Writing a path as a list of steps, the
places $`p`$ and $`q`$ overlap exactly when one is a prefix of the
other, and

```math
\operatorname{disjoint}(p, q) \implies p \not\sqsubseteq q \;\land\; q \not\sqsubseteq p
```

where $`\sqsubseteq`$ is "is a prefix of". A path and its extension
(`names` and `names.first`) are therefore never disjoint, and paths that
part at a dereference are not treated as disjoint.

`borrow_check_with_all_facts` sets a use-after-move finding aside when the
move and the later use both have matched facts in one body, on one compiler
local, with disjoint paths. Such findings are not in `violations()`; they
are listed by `refuted_by_disjoint_fields()` so a caller can see what was
dropped and why.

### How a method call takes its receiver

`join.receiver_mode_at(call)` answers, for a method-call node, how the
compiler borrowed the receiver:

| Source | Mode |
|---|---|
| `text.len()` | shared borrow |
| `items.push(1)` | two-phase mutable borrow |
| a receiver taken by value | none (a site Move fact covers it) |

A mode is reported when an implicit receiver borrow is followed in the text
by `.name(` and a call node starts at the receiver; of several such calls
(`a.b().c()`), the innermost is used. This is the input a mutation or
effect analysis needs to tell a reading call from a mutating one.

### A use after a call that only borrowed its receiver

The syntactic ownership check has no types, so it cannot tell a method
that borrows its receiver from one that consumes it. It records every
method call as a move of the receiver and reports each later use of the
receiver as a use after move:

```rust
pub async fn moved_before(text: String) -> usize {
    let length = text.len(); // recorded as a move of `text`
    drop(text);              // reported: use of `text` after move
    leaf().await;
    length
}
```

The compiler recorded a shared borrow of `text` for `text.len()`, so
`text` was not moved there. `borrow_check_with_all_facts`, and
`borrow_check_with_loan_facts` which builds on it, set such a finding
aside. Let `$`m`$` be how the compiler took the receiver of the call the
finding names as the move (absent when it recorded no receiver borrow
there), and `$`p`$` say whether that receiver expression is a use of the
finding's place. The finding is set aside exactly when

```math
p \;\land\; m \in \{\text{shared borrow},\ \text{mutable borrow},\ \text{two-phase mutable borrow}\}
```

The findings set aside are returned by
`RefinedBorrowReport::refuted_by_borrowed_receivers`, so a caller can see
each one and the reason. Three things never refute a finding:

- a call with no recorded receiver borrow, including one written inside a
  macro call, where the graph has no call node to attach the fact to;
- a receiver the compiler took by value or copied;
- a receiver that is not the finding's place, as in `other.absorb(text)`,
  where `text` is an argument that really is moved.

On the fixture `tests/fixtures/rust-facts/loans.rs` exactly one finding is
set aside for this reason, the one above, and it was not a qualified
finding: the syntactic check reported it without reservation.

### What does not change

A borrow row says where a borrow starts and of which place, not how long
it lasts, so on its own it removes no conflicting-borrow finding. The
[loan facts](#when-a-borrow-ends) add the extent over which each borrow is
live; with both, `borrow_check_with_loan_facts` sets aside a
conflicting-borrow finding when the earlier borrow is over, or when the
two borrows take different fields.

## Storage and drop points

Syntax shows where a variable is declared. It does not show where the
compiler ends the variable's storage or drops its value. The place-use file
also carries those points, as **place events**:

- **storage live**: the variable's storage begins (at its binding);
- **storage dead**: the storage ends (at the closing brace of its scope, or
  at an early exit);
- **drop**: the variable is dropped if it still holds a value. A **drop on
  unwind** is reached only while a panic unwinds the stack.

`ingest_published_uses` returns them as `RustUseFacts::events()`.
`join_variable_lifetimes` attaches each event to the identifier node whose
byte range is exactly the variable's binding, and returns one
`VariableLifetime` per variable.

```rust
pub fn scoped(flag: bool) -> usize {
    let guard = Guard(String::new());
    let length = {
        let inner = String::from("x");
        inner.len()
    };
    if flag {
        drop(guard);
        return length;
    }
    length + guard.0.len()
}
```

```text
 line                                   guard    length   inner
 let guard = Guard(String::new());      ┬ live
 let length = {                         │        ┬ live
     let inner = String::from("x");     │        │        ┬ live
     inner.len()                        │        │        │
 };                                     │        │        ┴ drop, dead
 if flag { drop(guard); return … }      │        │
 length + guard.0.len()                 │        │
 }                                      ┴ drop,  ┴ dead
                                          dead
```

`lifetime_of(node)` answers, for the binding of `guard`: one storage-live
event, its storage-dead events (one per way out of the scope), its drops on
ordinary paths and its drops on unwind. For `length`, a `usize`, there are
storage events and no drop, so `needs_drop()` is false.

A drop here comes from the compiler's representation **before drop
elaboration**. It is conditional: on the path through `drop(guard)` the
value was already moved out, and the drop at the closing brace does
nothing. A caller that needs to know whether a destructor really runs at a
point must combine the drop with the Move facts on the paths that reach it.

Events are recorded only for variables written in the source. Compiler
temporaries, drops of a part of a variable, and anything whose span lies in
a macro expansion are counted in the per-body ledger as excluded.

## Closures and async bodies

Syntax shows that a closure mentions a variable. It does not show how the
closure takes it, and it does not show which variables an async function
still holds while it is suspended. The place-use file carries both.

![The driver reads each closure's capture list and each suspension point; libcpg attaches captures to closure and variable nodes by exact byte range and lists the variables whose scope spans a suspension](../../diagrams/rust-facts-suspension-scope.svg)

### What a closure captures

A **capture** is one place a closure (or an async block) takes from the
function around it. The compiler chooses the **capture mode** from how the
closure uses the place:

| Mode | Meaning | Example in the closure body |
|---|---|---|
| `ByValue` | the place is moved or copied into the closure | `move` closures; a value that is consumed |
| `SharedRef` | the closure holds `&place` | `text.len()` |
| `MutRef` | the closure holds `&mut place` | `count += 1` |
| `UniqueRef` | the closure holds a reference that is immutable but exclusive; source code cannot write this kind | assigning through a captured `&mut` reference |

A closure captures the smallest place it needs. A `move` closure that reads
one field takes that field, not the whole variable; `path_len` counts the
field and dereference steps from the variable to the captured place.

```rust
pub fn captures(mut count: u32, text: String, pair: Pair) -> usize {
    let read = || text.len();
    let mut bump = || count += 1;
    bump();
    let size = read();
    let taken = move || pair.right;
    size + taken().len() + count as usize
}
```

| Closure | Captured variable | Mode | `path_len` | Use that caused it |
|---|---|---|---|---|
| `\|\| text.len()` | `text` | `SharedRef` | 0 | `text` |
| `\|\| count += 1` | `count` | `MutRef` | 0 | `count` |
| `move \|\| pair.right` | `pair` | `ByValue` | 1 | `pair.right` |

An `async` block captures in the same way. In
`let inner = async move { text.len() };` the block takes `text` by value,
and the capture is attached to the block's node.

`ingest_published_uses` returns the rows as `RustUseFacts::captures()`.
`join_captures` attaches each one to two graph nodes:

- the **closure node** (or `async` block node) whose byte range is exactly
  the capture's closure range: the expression from its parameter list, or
  from the `async` keyword, to the end of its body;
- the **identifier node** whose byte range is exactly the captured
  variable's binding.

A capture is attached only when exactly one node has each range. Otherwise
it is listed in `compiler_only()`. `captures_of(closure)` returns the
captures of one closure.

The generated body of an `async fn` also captures the function's
parameters. The compiler reports those captures at spans it marks as its
own desugaring, so the driver counts them as excluded: they are the
parameters, always taken by value.

### Where an async body may suspend

A **suspension point** is a place where an async body may return control
to its caller and be resumed later. In source code it is an `.await`; in a
generator it is a `yield`. The compiler represents both as a `yield`
terminator, and the driver records one row for each.

For `expr.await` the row's range is the `await` keyword. The operand has
been evaluated by then, and that is where the body suspends.
`join_suspensions` attaches each suspension to the await node that ends at
the same byte, when exactly one await node and one suspension end there.

**Resumption and cancellation.** A suspended body ends in one of two
ways: it is resumed, or it is dropped while suspended (cancelled). Both
are represented directly, in the control-flow facts: each `yield`
terminator has a `YieldResume` edge and, when the body has anything to
clean up, a `YieldDrop` edge to the code that runs on cancellation (see
the [control profile](../../../rust-facts/wire/docs/control-v2.md)). The
suspension rows described here add the source position of each suspension
and are carried in the place-use file. The state numbers and the stored
fields of the compiled state machine are not reported: the compiler
creates them in a later phase than the one the driver reads.

### Which variables are in scope across a suspension

A value that an async function holds while suspended stays alive for an
unbounded time: until the function is resumed, or dropped. For a lock
guard or a transaction handle that is usually a defect.
`variables_in_scope_across_suspensions` lists, for every suspension, the
variables in scope across it, and says whether each needs dropping.

```rust
pub async fn held(text: String) -> usize {
    let guard = text.clone();
    let got = leaf(1).await;
    guard.len() + got as usize
}
```

```text
 line                              text     guard    got
 pub async fn held(text: String)   ┬ live
 let guard = text.clone();         │        ┬ live
 let got = leaf(1).await;          ┿━━━━━━━━┿━━━━━━━━┯━━  suspension
                                   │        │        │ initialised after it
 guard.len() + got as usize        │        │        │
 }                                 ┴ drop   ┴ drop   ┴ dead
```

The result for the one suspension is `text` and `guard`, both with
`needs_drop` set: each owns a `String`. `got` is not listed.

**The rule.** Write `$`d`$` for the byte offset one past the statement that
declares the variable, `$`[s, e)`$` for the byte range of the suspension,
and `$`E`$` for the set of end offsets of the storage-end and drop events
the compiler reported for the variable in the suspending body. The
variable is in scope across the suspension when

```math
d \le s \quad\wedge\quad \bigl(E = \emptyset \;\vee\; e \le \max E\bigr).
```

Three points explain its shape:

- **`$`d`$` is the end of the declaring statement, not of the name.** The
  compiler makes a variable's storage live before it evaluates the
  initialiser. In `let got = leaf(1).await;` the storage of `got` is live
  across the await, but `got` holds nothing until the await completes.
  Measuring from the end of the statement leaves it out. A parameter has
  no declaring statement; its name is used.
- **Only events in the suspending body count.** The parameter `text` of an
  `async fn` has events in the outer function and in the generated body.
  Only the generated body suspends.
- **No reported end means the scope is still open.** `$`E = \emptyset`$`
  keeps the variable listed rather than dropping it silently.

`needs_drop` is set when the compiler emits a drop for the variable in
that body. A `usize` is in scope but needs no drop; a guard does.

**What the rule does not know.** It reads storage, not values. A variable
whose value was moved out before the suspension is still listed, because
its storage is still live:

```rust
pub async fn nested(text: String) -> usize {
    let inner = async move { text.len() };
    let first = inner.await;
    let guard = String::new();
    drop(guard);
    first + leaf(2).await as usize
}
```

| Await | Listed | Still holds a value there? |
|---|---|---|
| `inner.await` | `inner`, `text` | `inner` is the future being awaited; `text` was moved into the block |
| `leaf(2).await` | `first`, `guard`, `inner`, `text` | only `first`: `guard` was dropped by `drop(guard)`, `inner` was consumed by its await, `text` was moved into the block |

So the result is an upper bound: every variable that holds a value across
the suspension is listed, and some listed variables no longer hold one.
Deciding that a variable was moved on every path to the suspension needs
the control-flow facts and the Move facts together; that refinement is not
part of this query. The exact set of variables an async body stores across
each suspension comes from a later compiler phase; it is reported by
[`join_stored_variables`](#what-an-await-keeps).

## Which definition a call reaches

Syntax shows the name written at a call. Which code runs is decided by the
compiler's type checker. In

```rust
pub trait Shape {
    fn area(&self) -> u32;
    fn describe(&self) -> u32 {
        self.area() + 1
    }
}

pub struct Square(pub u32);
pub struct Circle(pub u32);

impl Shape for Square {
    fn area(&self) -> u32 {
        self.0 * self.0
    }
}

impl Shape for Circle {
    fn area(&self) -> u32 {
        3 * self.0 * self.0
    }
    fn describe(&self) -> u32 {
        self.area() + 2
    }
}

fn exact(square: &Square) -> u32 {
    square.area()
}

fn open(shape: &dyn Shape) -> u32 {
    shape.area()
}
```

both calls are written `.area()`. The first always runs `Square`'s method.
The second runs whichever method the value behind the pointer has. A
syntactic call graph must guess; the compiler knows.

![From the compiler's selection to the answer for a call node](../../diagrams/rust-facts-call-resolution.svg)

### Terms

- **Inherent method**: a method defined in `impl Type { … }`, without a trait.
- **Trait method**: a method a trait declares. An `impl Trait for Type`
  block **implements** it. A **provided method** is one the trait gives a
  body, which an `impl` may keep or replace.
- **Selection**: the compiler's choice of the one `impl` that makes a type
  satisfy a trait at a particular place in the code.
- **`dyn Trait`** (a trait object): a pointer whose target type is known
  only at run time. A method call through it is a **virtual** call.
- **Type parameter**: a placeholder such as `T` in `fn f<T: Shape>`. The
  function is compiled once for every type it is used with (an
  **instantiation**), so a call on a `T` has one answer per instantiation.
- **Definition path hash**: the compiler's stable 128-bit identifier of a
  definition. Two rows that carry the same hash name the same definition.
- **`Send`**, **`Sync`**, **`Copy`**: marker traits. A `Send` value may be
  moved to another thread; a `Sync` value may be shared between threads; a
  `Copy` value is duplicated instead of moved.

### What the driver reports for each call

One row per call terminator whose range is user text, with one of eight
kinds:

| Kind | When | Example from the fixture | What the row names |
|---|---|---|---|
| static | a free function or an inherent method | `double(1)`, `square.side()` | the definition written |
| trait-impl | a trait method, and the compiler selected one `impl` that defines it | `square.area()` | that `impl`'s method |
| trait-provided | a trait method, and the selected `impl` keeps the trait's body | `square.describe()` | the trait's method |
| virtual | a trait method called through `dyn Trait` | `shape.area()` in `open` | no single definition; candidates |
| generic | a trait method whose receiver is a type parameter or an `impl Trait` value | `shape.area()` in `generic<T: Shape>` | no single definition; candidates |
| builtin | an intrinsic, or a trait method the compiler implements itself, such as `clone` of a function pointer | (none in the fixture) | nothing |
| indirect | the callee is a value | `callback(1)` for `callback: fn(u32) -> u32` | nothing |
| unresolved | the compiler selected nothing in the calling body | (none in the fixture) | nothing |

The first three are **exact**: the row carries the path hash of the one
definition reached and, when that definition is written in the same file,
the byte range of its name. Virtual and generic are **open**: the row is
followed by **candidate** rows, one for each method of an `impl` of the
trait that is written in the same file.

Three things that are not call syntax are calls to the compiler, and are
reported the same way:

- an overloaded operator: `Square(1) + Square(2)` is trait-impl, reaching
  `Add::add` of `impl Add for Square`;
- an implicit dereference: `*kept` for `kept: Rc<u32>` is trait-impl,
  reaching `Deref::deref` in the standard library;
- calling a closure: `add(pointer)` is trait-impl, and the definition
  reached is the closure expression.

### The answer for a call node

`join_call_resolutions` attaches each row to its node, and
`ResolutionJoin::targets_at` turns it into one of four answers:

```rust
use libcpg::rustfacts::{CallTargets, ResolutionJoin, RustUseFacts};
use libcpg::NodeId;

fn describe(join: &ResolutionJoin, facts: &RustUseFacts, call: NodeId) -> String {
    match join.targets_at(call, facts) {
        Some(CallTargets::One(definition)) => format!("always runs node {definition:?}"),
        Some(CallTargets::Elsewhere) => "always runs one definition outside this file".into(),
        Some(CallTargets::OneOf { definitions, complete: true }) => {
            format!("runs one of exactly {} definitions", definitions.len())
        }
        Some(CallTargets::OneOf { definitions, complete: false }) => {
            format!("runs one of {} definitions, or another", definitions.len())
        }
        Some(CallTargets::Unknown) => "the compiler names no definition".into(),
        None => "no compiler fact is attached to this node".into(),
    }
}
```

For the example above:

| Call | Answer |
|---|---|
| `square.area()` | `One`: `area` of `impl Shape for Square` |
| `square.describe()` | `One`: `describe` of `trait Shape` |
| `circle.describe()` | `One`: `describe` of `impl Shape for Circle` |
| `shape.area()` in `open` | `OneOf`: both `area` methods, complete |
| `text.len()` for `text: String` | `Elsewhere`: `String::len` is in the standard library |
| `callback(1)` | `Unknown` |

**The algorithm**, in the order it runs:

```text
ANSWER(call node n):
  r := the row attached to n                      -- none: no answer
  if r is exact:
    t := the located node of r's definition       -- see "Locating" below
    return One(t) if t exists, else Elsewhere
  if r is open:
    L := the located nodes of r's candidates
    return OneOf(L, complete = r is flagged complete and |L| = r's candidate count)
  return Unknown
```

**Attaching a row.** A row is attached to the one call or operator node
whose byte range equals the row's range. The compiler gives a
parenthesised operand the range of its parentheses, and the graph gives
the operator node the range of their content, so enclosing parentheses are
removed first: `(Square(1) + Square(2))` attaches to the node
`Square(1) + Square(2)`. A range shared by two such nodes attaches to
neither.

**Locating a definition.** A row carries the range of the definition's
name, such as the `area` in `fn area`. That name lies inside the function's
node and inside every item that encloses it. The located node is the
function or closure node with the smallest range that contains the name;
if two of the smallest size contain it, none is located.

**When a candidate list is complete.** Let $`v`$ be the number of implementations of
the trait the compiler can see in this compilation (in this file and in
every library it links), $`e`$ the number of candidate rows
emitted, $`c`$ the candidate count in the call row and
$`\ell`$ the number of candidates the join located. The
driver sets the complete flag when

```math
v = e \quad\wedge\quad \text{no limit was reached},
```

and the join reports the list as complete when the flag is set and

```math
\ell = c .
```

So `complete: true` means: in this build, the call runs one of the listed
nodes and nothing else. For `value.clone()` on a `T: Clone` the flag is
not set, because `Clone` has implementations outside the file; the answer
is an empty, incomplete list.

Two properties of "complete" matter to a caller:

- It is a statement about **one compilation**. A crate that depends on
  this one can add an `impl`, and then the call can reach it.
- A generic call lists every implementation in the file, not only the ones
  the function is instantiated with. It is an upper bound for each
  instantiation.

### The call graph of one file

`RustUseFacts::callee_body` gives, for an exact call, the index of the
body it reaches when that body was compiled from the same file. That is a
call graph whose edges are the compiler's:

```rust
use libcpg::rustfacts::RustUseFacts;

/// (calling body, called body) for every call resolved inside the file.
fn exact_edges(facts: &RustUseFacts) -> Vec<(u32, u32)> {
    facts
        .calls()
        .iter()
        .filter_map(|call| Some((call.body, facts.callee_body(call)?)))
        .collect()
}
```

### Summaries over the compiler-resolved call graph

libcpg computes **procedure summaries**: one value per function that says
what calling it does, composed at each call site so that a caller's summary
includes its callees'. The solver evaluates callees first and iterates each
group of mutually recursive functions to a fixed point
([IFDS/IDE framework](../graph/ifds-ide-framework.md)). Everything it
concludes therefore rests on knowing, for each call, which function it
enters.

From the graph alone a call is resolved **by name**. On Rust that fails in
two directions:

- **A false edge.** When exactly one function in the file has a call's
  name, the call is taken for a call of it. Inside `Stack::len`, the call
  `self.items.len()` is taken for `Stack::len` calling itself. The real
  callee, `Vec::len`, is outside the file, so the call that makes the
  function's effects unknown is not seen at all.
- **A missed edge.** When two functions have the name, the call is left
  unresolved. `expr.eval()` with `eval` implemented for two types has no
  edge, the caller is summarised as doing anything, and a recursion
  through the call is not found.

`call_overrides` turns the attached call resolutions into a
[call-override map](../graph/ifds-ide-framework.md#replacing-the-callee-of-selected-calls):
for each call node with a resolution, the callee to use instead of the
graph's.

| The compiler says ([`CallTargets`](#the-answer-for-a-call-node)) | Override | Edge in the call graph | The summary composes |
|---|---|---|---|
| exactly one definition, a function of the graph | `Function` | caller → that function | that function's summary |
| exactly one definition outside the graph | `Outside` | none | an external call |
| a candidate set, a value, or one definition that is not a function node (a closure) | `NoSingleFunction` | none | an unresolved call |
| nothing attached to the call | no override | the graph's own | the graph's own |

The one map decides both the call-graph components, which order the
solver's work, and the callee each summary composes. That is what makes an
added call sound: its callee is in the caller's component or an earlier
one.

![The same file's call graph resolved by name and by the compiler: two self-recursions invented by name disappear, an external call appears, and a mutual recursion through a trait method is found](../../diagrams/rust-facts-call-graph.svg)

`analyze_effects_with_facts` solves effect summaries twice, from the graph
alone and over the overrides, and returns both. On the committed fixture
`callgraph.rs`, after libcpg's own `resolve_calls`:

| Function | By name | By the compiler | Why |
|---|---|---|---|
| `Stack::len` | recursive; reads state | not recursive; impure | `self.items.len()` is `Vec::len`, an external call |
| `Stack::is_empty` | reads state | impure | it calls `Stack::len` |
| `double` | impure | recursive with `Expr`'s `eval`; reads state | `expr.eval()` is resolved, and nothing in the cycle leaves the file |
| `<Expr as Eval>::eval` | recursive on itself; impure | recursive with `double`; reads state | `value.eval()` is the implementation for `u32`, not this one |
| `countdown`, `<u32 as Eval>::eval`, `constant` | unchanged | unchanged | both readings agree |
| `through_object` | impure | impure | a call through `dyn Eval` names no single function |

Here "impure" is the effect analysis's answer for a function that makes a
call whose effects are unknown. The first two rows are the important ones:
by name the summaries were too favourable, and the compiler's answer
corrects them.

```rust
use libcpg::rustfacts::{
    analyze_effects_with_facts, call_overrides, join_call_resolutions, JoinRefusal,
    RefinedEffects, RustUseFacts,
};
use libcpg::{CodePropertyGraph, IfdsCaps};

/// Effect summaries by name and by the compiler, for a graph on which
/// `resolve_calls` has already run.
fn effects(cpg: &CodePropertyGraph, facts: &RustUseFacts) -> Result<RefinedEffects, JoinRefusal> {
    let resolutions = join_call_resolutions(cpg, facts)?;
    let overrides = call_overrides(cpg, &resolutions, facts)?;
    // overrides.removed_edges() and overrides.added_edges() say what changed.
    analyze_effects_with_facts(cpg, &IfdsCaps::default(), &overrides)
}
```

`CallGraphOverrides::overrides()` is the map itself, for use with
`solve_summaries_with_overrides` and any other summary domain.

Rules, modelled in
[`RustFactsCallGraph.v`](../../../formal/rocq/RustFactsCallGraph.v):

- a call without an attached resolution keeps the graph's callee (F0);
- an override says exactly what the compiler said (F1);
- an edge that disappears is the name-based reading of an overridden
  call, and an edge that appears is a call the compiler resolved to that
  function (F2);
- every callee a summary composes is an edge of the call graph the work
  is ordered by (F3);
- with no overrides the call graph and the summaries are the graph's own
  (F4);
- facts of another source text are refused (F5).

No pushdown system is involved. The summary solver is the
procedure-summary form of IFDS (Reps, Horwitz and Sagiv 1995,
[doi:10.1145/199448.199462](https://doi.org/10.1145/199448.199462)), which
is the instance of a weighted pushdown system whose weights are
distributive functions (Reps, Schwoon, Jha and Melski 2005,
[doi:10.1016/j.scico.2005.02.009](https://doi.org/10.1016/j.scico.2005.02.009)).
A pushdown system would add queries restricted to a set of call stacks,
which no libcpg analysis asks.

What this does not do:

- A `dyn` or generic call is not composed over its candidate set; it
  stays unresolved, as by name.
- Overloaded operators and implicit dereferences are calls to the
  compiler but not call nodes of the graph. They are counted
  (`not_call_nodes`) and not overridden, so a function that calls only
  through an operator is not made impure by it.
- Only effect summaries have an entry point here. Taint, null-flow, heap
  and exception summaries can use the same map but are not wired to it.
- Nothing is written to the graph: `Call::target` and the call edges stay
  as `resolve_calls` left them.

### An authorization check reached through another receiver

`analyze_missing_authz` finds a state-changing call that lacks a check its
peers carry. It compares checks by their syntax: the **fingerprint** of a
guard is the list of its nodes in postorder, each named by its kind, with
a call named by the path of its callee. Two calls of one method written
through different receivers have different fingerprints:

```rust
pub fn fourth(policy: &Admin, db: &mut Store, user: u32, id: u32) {
    if policy.authorize(user) {        // the guard four peers carry
        db.delete(id);
    }
}

impl Service {
    pub fn fifth(&self, db: &mut Store, user: u32, id: u32) {
        if self.policy.authorize(user) {   // the same method, through a field
            db.delete(id);                 // reported: lacks the peers' guard
        }
    }

    pub fn sixth(&self, db: &mut Store, id: u32) {
        db.delete(id);                     // reported, correctly: no guard
    }
}
```

The compiler resolved both `authorize` calls to the same definition.
`refine_authz_with_resolutions` re-reads each guard as a **shape**: a
postorder list of its nodes in which each node is named as follows.

| Node | Name in the shape | Why |
|---|---|---|
| call the compiler resolved to exactly one definition | `Resolved(d)`, the definition | this is the one place the spelling is relaxed |
| callee expression of such a call, when it is only a path of names (`policy.authorize`, `self.policy.authorize`) | left out | the definition already says what is called |
| callee expression that contains anything else, such as a call (`self.other().authorize`) | kept, node by node | a call inside the receiver must not be hidden |
| any other call | `UnresolvedCall` | a shape containing one never covers |
| identifier proved to be an immutable function parameter (see below) | `Parameter(name)` | a parameter is the caller's value; its name keeps `authorize(user)` apart from `authorize(id)` |
| member name of a field access or method call | `Name(text)` | it names no value |
| any other identifier (a `let` or pattern binding, a `mut` parameter, a closure parameter, a constant, `Ok`, `Err`) | `UntrackedValue` | its value is not known to be the peers'; a shape containing one never covers |
| literal | `Literal(text)` | the source text, so `7u32` and `0` differ |
| every other node (operators, field accesses, argument lists) | its syntactic fingerprint | unchanged |

```text
guard                          shape (postorder; d is the resolved definition of authorize)
policy.authorize(user)         Parameter(user), Unknown(arguments), Resolved(d)
self.policy.authorize(user)    Parameter(user), Unknown(arguments), Resolved(d)
!self.policy.authorize(user)   Parameter(user), Unknown(arguments), Resolved(d), UnaryOperator(!)
self.policy.authorize(id)      Parameter(id), Unknown(arguments), Resolved(d)
self.policy.authorize(GUEST)   UntrackedValue, Unknown(arguments), Resolved(d)
```

An identifier is **proved to be an immutable, by-value parameter** when
the graph and the compiler agree (`parameter_is_proved`). The syntactic
graph's definition-use edges do not see a binding made by a pattern or a
closure parameter, so they are not enough. The compiler's list of
declared variables (the type facts of
[the next section](#type-facts-of-a-variable)) names every variable of
every body with the place its name is bound. The identifier `user` is the
parameter when all of these hold:

| Condition | What it rules out |
|---|---|
| every definition-use edge into it comes from one parameter node | a `let` binding, an assignment, a constant the graph does see |
| the driver recorded every call and variable of the file (`RustUseFacts::resolution_excluded` is 0) | a variable missing from the list, such as one bound inside a macro call |
| the compiler declares exactly one variable called `user` within the enclosing function's text, closures included (`r#user` counts as `user`) | a shadowing pattern, `if let`, match arm or closure parameter |
| that variable's name is the first thing in the parameter | a `mut` parameter, which can be reassigned or mutably borrowed, and a destructuring pattern |
| the compiler says its type is `Copy` | `&mut T`, through which the value can change |
| the parsed parameter is `name: T` with `T` a primitive scalar (`u32`, `bool`, …), and the parsed file has no type, alias or generic parameter of that name, no import that mentions it, no glob import, no macro call outside a function body or in a function enclosing the parameter, and no parse error | a reference, a raw pointer, `mut`, or a type alias, generic parameter, import or macro that hides one |
| the parsed body of the function holds only `let` variables: no import, item, `const`, `static`, nested function or macro call | `const user`, `use X as user`, or a macro that expands to one, each of which binds a name without being a variable |

Write `$`\sigma(g)`$` for the shape of guard `$`g`$`. A site **runs
when `$`g`$` holds** when `$`g`$` is the condition of an `if` or a
`while` and the site lies in the block that statement runs on a true
answer. For a finding with site `$`s`$`, let `$`C(s)`$` be the
conditions `$`s`$` is control dependent on and runs when they hold. A
witness `$`w`$` of an expected guard (a guard at a peer site) is
**covered** when some peer site runs when `$`w`$` holds and

```math
\sigma(w)\ \text{names at least one resolved call} \;\land\; \sigma(w)\ \text{names no unresolved call and no untracked value} \;\land\; \exists g \in C(s):\ \sigma(g) = \sigma(w)
```

and the finding is set aside when it expects at least one guard, every
expected guard has a witness, and **every** witness of every expected
guard is covered. A guard is expected because many peers carry it, so one
peer that happens to match the site is not enough. The findings set aside
are returned
by `RefinedAuthzAnalysis::refuted_by_resolved_guards`; the rest of the
analysis result is unchanged.

The fixture `tests/fixtures/rust-facts/authz.rs` has twenty-six
functions that delete a row. The analysis reports sixteen of them; with
the facts, one is set aside:

| Function | Guard at the deletion | Without facts | With facts |
|---|---|---|---|
| `baseline`, `first` to `fourth`, `peer_six` to `peer_ten` | `if policy.authorize(user)` | not reported | not reported |
| `fifth` | `if self.policy.authorize(user)` | reported | **set aside** |
| `sixth` | none | reported | reported |
| `seventh` | `if !self.policy.authorize(user)` | reported | reported: the shape has a negation |
| `eighth` | `self.policy.authorize(user);` with the answer discarded | reported | reported: not a condition |
| `ninth` | `if self.policy.authorize(user) \|\| user == 7` | reported | reported: the shape has another operand |
| `tenth` | deletion in the `else` branch of the check | reported | reported: does not run when the check holds |
| `eleventh` | `if self.policy.authorize(GUEST)` | reported | reported: a constant is an untracked value |
| `twelfth` | `if self.policy.authorize(7u32)` | reported | reported: a literal, not a parameter |
| `thirteenth` | `if self.other().authorize(user)` | reported | reported: the receiver contains a call |
| `fourteenth` | `if !self.policy.authorize(user) { return; }` before the deletion | reported | reported: not in the block run when a condition holds |
| `fifteenth` | `let user = GUEST + user;` then `if self.policy.authorize(user)` | reported | reported: `user` is no longer only the parameter |
| `sixteenth` | `user = GUEST;` then `if self.policy.authorize(user)` | reported | reported: `user` was reassigned |
| `seventeenth` | `if self.policy.authorize(id)` | reported | reported: another parameter is checked |
| `eighteenth` | `let (user, _) = (GUEST, user);` then `if self.backup.authorize(user)` | reported | reported: two variables are called `user` |
| `nineteenth` | `if let Some(user) = Some(GUEST + user)` around the check | reported | reported: two variables are called `user` |
| `twentieth` | the check inside a closure `\|user: u32\| …` | reported | reported: two variables are called `user` |

`thirteenth` and `fourteenth` are guarded correctly and stay reported.
The rule accepts only what it can compare node for node, so it leaves
some false findings in place and removes no true one that the cases
above describe.

What the rule does and does not establish:

- **Only the callee path of a resolved call is relaxed, and all peers
  must agree.** Operators, arguments, field accesses, names and literals
  must match, for every peer guard and not just one. A negated
  check, a check joined to another condition, a check of another
  constant, a call of a different definition, and a guard that checks a
  field instead of calling anything are all left reported.
- **An unresolved call never counts.** A guard call decided at run time
  (`&dyn Policy`) or per instantiation (`impl Policy`) has no single
  resolved definition, and a call written inside a macro call has no
  attached fact. Either leaves the finding in place.
- **The site must run when the check holds.** The graph's
  control-dependence edges do not say which branch a site is on, so the
  rule reads it from the syntax: the site must lie in the block an `if`
  or `while` runs on a true answer, and so must a peer site for the
  witness. The `else` branch, code after an early return, a loop or
  `match` that merely contains the site, and a call statement whose
  answer is discarded do not qualify.
- **Parameters are compared by name.** `authorize(user)` and
  `authorize(id)` differ, and so do peers that name the same parameter
  differently; such a finding stays. What a caller passes for the
  parameter is not compared.
- **An identifier that is not a proved immutable, by-value parameter
  never matches.** A `let` or pattern binding, a closure parameter, a
  `mut` parameter, a reference, a constant and an enum constructor are
  untracked values, so a guard that contains one (`if let Ok(_) = …` for
  example) is never accepted.
- **A file with an unrecorded call or variable gets no refinement.** The
  driver counts what it could not record per body, calls and variables
  together, and the facts do not say where a body lies in the text. Any
  such count therefore disables the parameter proof for the whole file.
  A call inside a macro call (`println!`) is enough.
- **Only primitive scalar arguments are accepted, in functions without
  items or macro calls.** A newtype such as `UserId`, and a function
  that calls `println!`, get no refinement. Both conditions are read
  from the parsed tree the graph was built from, node by node, so
  comments and literals cannot be mistaken for code. They are the
  parser's answer and not the compiler's: the type check assumes the
  only ways to redeclare a primitive's name are the ones listed in the
  table, and a glob import or an item-position macro call anywhere in
  the file refuses every parameter.
- **The check itself is not analysed.** A finding set aside is one whose
  site runs under the same check as its peers. It is not proved
  authorised, which is why it is returned with its reason instead of
  being dropped.
- **The graph must carry control dependence** (`PdgBuilder::build_all`).
  Without it no site has a condition and no finding is set aside.

### Type facts of a variable

For each variable written in the source, the driver asks the compiler
four questions about its type and publishes the answers in one row:

| Property | Meaning | `count: u32` | `text: String` | `shared: Rc<u32>` | `cell: Cell<u32>` |
|---|---|---|---|---|---|
| `copy` | duplicated on use instead of moved | holds | does not | does not | does not |
| `send` | may be moved to another thread | holds | holds | does not | holds |
| `sync` | may be shared between threads | holds | holds | does not | does not |
| `needs_drop` | a value runs code when it goes out of scope | does not | holds | holds | does not |

Each answer is `Holds`, `DoesNotHold` or `Undecided`. For a type parameter
`T`, `DoesNotHold` means "not guaranteed by the bounds on `T`". The answer
is `Undecided` when the type contains an `impl Trait` value or the state
of an async body: deciding those needs a later compiler phase than the
one the driver reads. `join_local_types` attaches each row to the node of
the variable's name where it is bound, including the `self` of a method.

### A value that is not `Send`, kept across an await

A future that keeps a value across an `.await` stores it inside itself. If
the value is not `Send`, neither is the future, and it cannot be handed to
a multi-threaded executor. `not_send_across_suspensions` combines the
[in-scope rule](#which-variables-are-in-scope-across-a-suspension) with
the type facts:

```rust
pub async fn holds_shared(shared: Rc<u32>) -> u32 {
    let kept = Rc::clone(&shared);
    let value = leaf().await;
    value + *kept
}
```

The result for the one await is `shared` and `kept`. `value` is not
listed: it is initialised after the await. A variable is listed when it is
in scope across the suspension and the answer to `send`, in the body that
suspends, is `DoesNotHold`. An `Undecided` answer is never reported.

The list inherits the bound of the in-scope rule: a variable whose value
was moved out before the await is still listed.
[`not_send_stored_across_suspensions`](#what-an-await-keeps) starts from
the variables the compiler stores instead.

### What this family does not carry

- **Implementations outside the file.** A candidate is listed only when
  its text is in the compiled file. Others make the list incomplete.
- **Which instantiation.** A generic call is not resolved per caller.
- **Specialisation.** The unstable feature that lets one `impl` override
  another is not modelled; the selected `impl` is reported as is.
- **Coercions and adjustments.** The automatic borrows and dereferences
  the compiler inserts around a receiver are not reported as rows; the
  receiver's borrow mode is in the [place-use rows](#how-a-method-call-takes-its-receiver).
- **`Send` of a future.** The type rows do not answer it for a variable
  that holds a future. The variables that decide it are listed by the
  [loan family](#what-an-await-keeps).

## When a borrow ends

Syntax shows where a borrow starts. Where it ends is decided by the
compiler's region inference, so the syntactic check has to guess: it keeps
a borrow alive for as long as any later use of the variable holding the
reference can be reached. That guess is wrong in two common shapes, and
both produce a conflicting-borrow finding on code the compiler accepts.

![From the borrow checker's loans to a refuted finding](../../diagrams/rust-facts-loans.svg)

### Terms

- **Loan**: one borrow as the borrow checker sees it: the place borrowed,
  how (shared or mutable), and the program points at which it is live.
- **Live**: a loan is live at a point when the reference it created, or a
  reference derived from it, may still be used later.
- **Live extent**: the smallest byte range of the source that contains the
  borrow expression and every user-written statement at which the loan is
  live. It is a range, so it can cover text between two live statements.
- **Over in a range**: a loan is over in a byte range when the range lies
  wholly outside the live extent. No statement in such a range runs while
  the loan is live.
- **Two-phase loan**: the mutable borrow of a method call's receiver. It
  is *reserved* when the receiver is evaluated and *activated* when the
  call happens, so the arguments in between may still read the receiver
  (`values.push(values.len())`).
- **Stored variable**: a variable the compiler keeps in the state of an
  async body across one of its suspension points.

### What the driver reports for each loan

The driver runs the compiler's borrow checker after it has finished
reading every body, because borrow checking consumes the form of the code
the other families are read from. A file the borrow checker rejects yields
no fact file at all.

For each loan whose borrow expression is text the user wrote, a row holds:

| Field | Meaning |
|---|---|
| kind | shared, mutable, two-phase mutable, or unique (the exclusive borrow a closure takes) |
| borrow range | the byte range of the borrow expression: `&text`, `&mut pair.left`, or the receiver `values` of `values.push(1)` |
| live extent | defined above; always contains the borrow range |
| live at a suspension | the loan is live at an `.await` of its body |
| live at return | the loan is live when its body returns: the reference escapes |
| activated | a two-phase loan that the body makes exclusive |

Borrows the compiler inserts for itself (the iterator of a `for` loop, the
future being awaited, the checks of a `match`) are counted in the body's
ledger as excluded and not reported.

The live extent is computed from the borrow checker's own answer. The
borrow checker gives, for each loan, the points at which it *goes out of
scope*. The live points are the points control can reach from the borrow
without entering one of those:

```text
live_points(borrow, ended):
    live    <- {}
    pending <- [borrow]
    while pending is not empty:
        point <- pending.pop()
        for next in successors(point):          # next statement, or the targets of a jump
            if next is in ended:  continue      # the loan is over from here on
            if next is not in live:
                live.add(next); pending.push(next)
    return live

live_extent(borrow_range, live):
    extent <- borrow_range
    for point in live, skipping compiler-written unwind code:
        extent <- smallest range containing extent and the range of point
    return extent
```

In interval terms, with the borrow at `$`[s, e)`$` and the live statements
at `$`[s_i, e_i)`$`, the extent is
`$`[\min(s, \min_i s_i),\ \max(e, \max_i e_i))`$`.

### A borrow that ended around a loop

```rust
pub fn alternating(mut values: Vec<u32>) -> u32 {
    let mut total = 0;
    for index in 0..3 {
        let last = &values;
        total += last.len() as u32;
        let edit = &mut values;
        edit.push(index);
    }
    total
}
```

The syntactic check sees `last` used again on the next iteration, which is
reachable from `&mut values`, and reports a conflict between `&values` and
`&mut values`. The compiler's loan for `&values` has the live extent
`last = &values; total += last.len() as u32`, which ends before
`&mut values` starts.

`borrow_check_with_loan_facts` sets a conflicting-borrow finding aside when
the earlier borrow has at least one loan and the later borrow lies outside
the live extent of every one of them. Such findings are listed by
`refuted_by_ended_loans()`.

| Check | `alternating` |
|---|---|
| `borrow_check` (syntax only) | 1 conflicting borrow |
| `borrow_check_with_all_facts` | 1 conflicting borrow: both borrows are of all of `values` |
| `borrow_check_with_loan_facts` | none; 1 listed by `refuted_by_ended_loans()` |

The rule is one-sided. An extent is a range, so it can be larger than the
set of statements at which the loan is live, and a larger extent only
makes the rule refuse to act. A finding with no loan fact for its earlier
borrow is always kept.

### Borrows of two fields

```rust
pub fn fields(mut pair: Pair) -> usize {
    let left = &mut pair.left;
    let right = &pair.right;
    left.push_str(right);
    pair.left.len()
}
```

Here both loans are live together, so the first rule does not apply. The
place-use rows say that the two borrows start from the same variable and
take the paths `.0` and `.1`. Two paths that first differ at two field
steps name places that do not overlap, so the borrows cannot conflict
whatever their kinds. `borrow_check_with_loan_facts` adds such a finding to
`refuted_by_disjoint_fields()`, next to the
[moves of different fields](#moves-of-different-fields).

### What an await keeps

For each `.await` the driver reports the variables the compiler lays out
in the state of the async body. `join_stored_variables` attaches each to
its suspension fact and to the identifier node of its binding.

```rust
pub async fn pending() -> u32 {
    let future = leaf();
    future.await
}

pub async fn holds_shared(shared: Rc<u32>) -> u32 {
    let kept = Rc::clone(&shared);
    let value = leaf().await;
    value + *kept
}
```

| Await | In scope ([upper bound](#which-variables-are-in-scope-across-a-suspension)) | Stored |
|---|---|---|
| `future.await` | `future` | nothing: the await consumes `future` |
| `leaf().await` in `holds_shared` | `shared`, `kept` | `shared`, `kept` (`shared` is not read again, but must be dropped when the body ends) |

`not_send_stored_across_suspensions` reports the stored variables whose
type is not `Send`. Because the list is the compiler's own, it is also the
list that decides whether the future is `Send`.

One case looks surprising and is correct: a variable that was borrowed and
then moved before the await is still stored.

```rust
pub async fn moved_before(text: String) -> usize {
    let length = text.len();
    drop(text);
    leaf().await;
    length
}
```

The compiler keeps the slot of `text` because it was borrowed by
`text.len()`, and it does count that slot when it decides whether the
future is `Send`. The query reports what the compiler does, not what a
more precise analysis could conclude.

### What a cancellation at an await drops

An async body is **cancelled** by dropping its future while it is
suspended at an await. The body does not run further; the values the
suspended state holds are dropped. A lock guard is released, a buffer is
freed, a half-finished transaction is rolled back by its guard. Which
values those are decides whether cancelling at that await is harmless.

`cancellation_drops` lists them. For each suspension it takes the
variables the compiler stores there and keeps those whose type, in the
suspending body, needs or may need drop:

```rust
pub async fn checkpoint(text: String, count: u32) -> usize {
    let guard = Guard(count);
    let scratch = String::from("done");
    drop(scratch);
    let first = leaf().await;   // cancelling here drops: text, guard
    let size = text.len() + first as usize;
    drop(guard);
    let second = leaf().await;  // cancelling here drops: text
    size + second as usize + text.len()
}
```

```
               scratch  guard   text
  let guard       ·       █       █
  let scratch     █       █       █
  drop(scratch)   ░       █       █
  ── await 1 ──   ░       █       █     dropped on cancel: text, guard
  drop(guard)     ░       ░       █
  ── await 2 ──   ░       ░       █     dropped on cancel: text

  █ holds a value    ░ in scope, value given up    · not yet declared
```

Let `$`K(s)`$` be the variables the compiler stores at suspension
`$`s`$`, `$`b(s)`$` the body that suspends there, and `$`d(v, b)`$` the
compiler's answer to "does the type of `$`v`$` in body `$`b`$` need
drop". The list for `$`s`$` is

```math
\{\, v \in K(s) \;:\; d(v, b(s)) \ne \text{no} \,\}
```

and each row says whether the answer was `Needed` or `Undecided`.

| Row field | Meaning |
|---|---|
| `suspension`, `await_node` | the suspension, and its await expression when the graph has one |
| `declaration` | the binding of the variable |
| `drop` | `Needed`: the compiler treats the type as needing drop. `Undecided`: it could not decide |
| `stored`, `local_type` | the two facts the row rests on |

The scope-based list
([`variables_in_scope_across_suspensions`](#which-variables-are-in-scope-across-a-suspension))
cannot give this answer. At the second await above it lists `text`,
`guard` and `scratch` as in scope and needing drop, because it does not
track that `guard` and `scratch` were given up. On the fixture
`tests/fixtures/rust-facts/cancellation.rs` the compiler's list is `text`
and `guard` at the first await and `text` alone at the second.

Three limits:

- **A row means "may be dropped".** The compiler keeps a slot for a
  variable whose value was moved out on some path when it was borrowed
  earlier, and such a slot is listed.
- **A type parameter is `Needed`.** For `value: T` the compiler answers
  that `T` needs drop, because some instantiation may.
- **The list is no proof of absence.** A stored variable without a type
  fact is not listed, and an await written inside a macro call has rows
  but no `await_node`.

### What this family does not carry

- **Which place a loan borrows.** The loan row has the borrow expression's
  range; the place and its field path are in the
  [place-use row](#field-uses-and-borrows) with the same range.
- **Regions and outlives constraints.** Only their consequence, the live
  extent, is reported.
- **The exact set of live statements.** The extent is their enclosing
  range.
- **Borrows inside macro expansions.** They are counted as excluded.
- **Lifetimes across functions.** A loan that is live at return is flagged;
  what the caller may do with the returned reference is not reported.

## Which locks are taken, and in what order

Two threads **deadlock** when each waits for something the other holds
and neither can proceed. The commonest cause in lock-based code is a
**lock-order inversion**: one function takes lock `A` and then lock `B`
while another takes `B` and then `A`. Each can take its first lock and
then wait for ever for its second (Coffman, Elphick and Shoshani, 1971,
[doi:10.1145/356586.356588](https://doi.org/10.1145/356586.356588)).

libcpg has an analysis for this,
[`lock_order_deadlocks`](../graph/deadlock-analysis.md). On Rust it had
nothing to read, because three questions cannot be answered from syntax:

| Question | Why syntax cannot answer it | Compiler fact that does |
|---|---|---|
| Does this call take a lock? | `door.lock()` may be any method named `lock` | the call resolves to an inherent method of `std::sync::Mutex` or `RwLock` |
| Which lock? | `self.balance` and `self.history` are different locks; `LEFT` written in two functions is the same one | the definition of the `static` or struct field the receiver refers to |
| Until when is it held? | Rust has no unlock call; the lock is released when its guard is dropped | where the guard variable is moved away or dropped |

![From the compiler's resolution of each call to lock-order deadlock candidates](../../diagrams/rust-facts-lock-order.svg)

### Terms

- A **lock** is a value of type `std::sync::Mutex<T>` or
  `std::sync::RwLock<T>`.
- An **acquisition** is a call that waits for a lock and returns holding
  it: `Mutex::lock`, `RwLock::read` or `RwLock::write`.
- An acquisition is **exclusive** when nobody else can hold the lock at
  the same time (`lock`, `write`) and **shared** when other shared
  holders are allowed (`read`).
- A **guard** is the value an acquisition returns
  (`MutexGuard`, `RwLockReadGuard`, `RwLockWriteGuard`). The lock is
  released when the guard is dropped.
- A **hold** is the stretch of source text over which a guard keeps its
  lock.
- A **deadlock candidate** is a finding that some schedule of the
  functions involved may deadlock. It is advisory: the analysis does not
  know which functions actually run at the same time.

### What the driver reports for each acquisition

The driver looks at every call of every body. A call is a **candidate**
when the compiler resolved it to an inherent method of the standard
library's `Mutex` or `RwLock`. It finds those two types by the names the
compiler itself gives them (its diagnostic items), not by the text of a
path, so an alias, a re-export or a `use ... as` makes no difference,
and a user method named `lock` is never a candidate.

```text
CLASSIFY(call):
  if the callee is not an inherent method of Mutex or RwLock:
      not a candidate                          -- not counted
  if the call is not written in the user's text, or the method is not
     lock, read or write:
      excluded                                 -- counted in the ledger
  else:
      emitted, with mode exclusive (lock, write) or shared (read)
```

`try_lock`, `try_read`, `try_write`, `get_mut`, `into_inner` and the
other methods are excluded on purpose: none of them waits while holding
another lock in a way that orders the two.

For an emitted call the driver names the lock and the guard by two short
walks over the body's assignments. Both stop after `TRACE_CAP = 8`
steps, so the work per call is bounded.

```text
TRACE-LOCK(receiver):                          -- which lock is this?
  x <- receiver
  repeat at most 8 times:
      if x is a reference to a static S:        return Static(S)
      if x is assigned exactly once, from a place whose last
         projection is field F of a struct:     return Field(F)
      if x is assigned exactly once, from a copy, move, borrow or
         dereference of local y:                x <- y
      else:                                     return Untraced
  return Untraced

TRACE-GUARD(result):                           -- which variable holds it?
  x <- result
  repeat at most 8 times:
      if x is a variable written in the source: return Variable(x)
      if x is moved to exactly one local y
         (through unwrap, expect, ?, a pattern): x <- y
      else:                                     return Temporary
  return Temporary
```

A lock is therefore identified by its **declaration**: one `static`, or
one field of one struct type. Two instances of a struct share the
identity of the field. That is the usual abstraction for static
lock-order checking (Engler and Ashcraft, 2003,
[doi:10.1145/945445.945468](https://doi.org/10.1145/945445.945468)); it
is also why a finding is a candidate and not a proof.

Each emitted acquisition is one 80-byte row in an extension frame with
tag `0x800F`. Every body also gets one ledger frame, tag `0x8010`, with
the number of candidates, emitted and excluded calls.

| Bytes | Field | Meaning |
|---|---|---|
| 0–3 | body | the function, closure or async body containing the call |
| 4–7 | basic block | the block whose terminator is the call |
| 8–11 | source | the source file (always the one file) |
| 12 | mode | 1 exclusive, 2 shared |
| 13 | primitive | 1 `Mutex`, 2 `RwLock` |
| 14 | lock kind | 1 static, 2 field, 3 untraced |
| 15 | zero | any other value is refused |
| 16–31 | lock | definition hash of the static or field; zero when untraced |
| 32–47 | call range | byte range of the acquiring call, receiver included |
| 48–63 | declared range | byte range of the lock's declared name, or zero when it is declared outside the file or untraced |
| 64–79 | guard range | byte range of the guard variable's name in its binding, or zero for a temporary |

A fact file written before these frames existed has neither tag. It is
still accepted, and `RustUseFacts::locks_reported()` is `false` for it,
which is different from "reported, and there were none".

### Attaching an acquisition to the graph

`join_lock_acquisitions` pairs each acquisition with four nodes, each by
an exact byte range:

| Node | Found by |
|---|---|
| the acquiring call | the call node whose range is the call range |
| the **process** | the innermost function, method or closure node containing the call |
| the lock | the identifier node at the declared range |
| the guard | the identifier node at the guard range |

An acquisition with no call node or no enclosing function is listed in
`LockJoin::compiler_only()` and takes no further part. The lock and the
guard are optional: an untraced lock has no node, and neither has a
temporary guard.

### From guards to holds

Write `a` for the byte at which the acquiring call ends,
`M` for the start bytes of the statements that move the whole guard
variable away (`drop(guard)`, `return guard`, passing it to a function),
and `D` for the end bytes of the places where the compiler drops the
guard on a path that does not unwind. Only positions at or after `a`
count. The hold is the half-open byte interval from `a` to `r`, where

```math
r \;=\;
\begin{cases}
\min M & \text{if } M \neq \emptyset \\
\max D & \text{if } M = \emptyset \text{ and } D \neq \emptyset \\
a & \text{otherwise (a temporary guard, or nothing recorded)}
\end{cases}
```

The two cases differ for a reason. After the **first move** some path no
longer holds the lock here, so claiming it is held beyond that point
would invent an ordering. Without a move, some path holds the lock until
the **last drop** (an early `return` drops the guard earlier on its own
path only), so ending the hold sooner would miss an ordering.

A temporary guard, as in `*LEFT.lock().unwrap() += 1;`, holds nothing
past its call. In fact the temporary lives to the end of its statement;
the row has no variable to follow, so the rest of that statement is not
covered (see [the limits](#what-this-family-does-not-carry-2)).

### Ordering the steps of a function

For each process the holds and calls become one list of **steps**:
`Acquire` at `a`, `Release` at `r`, and `Call` at the start of each call
that the compiler resolved to exactly one function or closure of the
file. The list is sorted by byte position. At one position the order is:
releases of locks acquired earlier, then acquires and calls, then the
release of a lock acquired at that same position. Two properties follow,
and both are proved in the model:

- a hold's acquire precedes its own release;
- a lock released at the position where another is acquired is not held
  together with it.

`lock_order_deadlocks` then builds the **lock-order graph**. Its
vertices are locks. There is an edge `` $`A \to B`$ `` when some process
acquires `B` while it holds `A`, either directly or inside a function it
calls while holding `A`. A finding is reported for each strongly
connected set of locks, meaning a set in which every lock reaches every
other along edges, that has at least one edge with an exclusive
acquisition:

```math
\text{finding}(C) \iff
C \text{ is a strongly connected component with an edge, and }
\exists\,(A \to B) \in C:\ \text{mode}(A) = \text{exclusive} \ \lor\ \text{mode}(B) = \text{exclusive}
```

A cycle made only of shared acquisitions is not reported, because
readers do not exclude each other. The solver is the one the graph
analysis already had; [design record 0078](../../design/0078-lock-order-from-supplied-evidence.md)
describes how it came to accept steps from outside the graph.

An acquisition whose lock has no node contributes no step. It is listed
in `LockOrderReport::not_ordered()` with the reason:

| Reason | Meaning |
|---|---|
| `UntracedLock` | the driver could not name the lock, for example a `&Mutex<T>` parameter |
| `LockDeclaredElsewhere` | the lock is a static or field declared outside this file |

### Worked example

`tests/fixtures/rust-facts/locks.rs` has two inversions; its other
functions are shapes that must stay silent. From syntax alone
`communication_deadlocks` reports nothing for it. With the facts:

| Functions | What they do | Result |
|---|---|---|
| `left_then_right`, `right_then_left` | take two `static` mutexes in opposite orders | **reported**: cycle over `LEFT`, `RIGHT` |
| `Account::deposit`, `Account::audit` | take two mutex fields in opposite orders | **reported**: cycle over `balance`, `history` |
| `table_then_index`, `index_then_table` | read two `RwLock`s in opposite orders | silent: all acquisitions are shared |
| `first_released_then_second`, `second_then_first` | opposite orders, but the first calls `drop(first)` before taking the second | silent: `FIRST` is released before `SECOND` is acquired |
| `bump_left` | a temporary guard | silent: one acquire, one release |
| `try_left` | `try_lock` | silent: excluded by the driver |
| `reset_table` | `if let Ok(mut table) = TABLE.write()` | silent: one lock |
| `close` | calls `Door::lock`, a user method | silent: not a candidate; it is a call step |
| `through_parameter` | locks a `&Mutex<u32>` parameter | silent, and listed as `UntracedLock` |

`examples/rust_facts_lock_order.rs` prints:

```text
from syntax alone: 0 findings
21 acquisitions attached, 0 not
lock-order cycle over ["LEFT", "RIGHT"]
  in `pub fn left_then_right() -> u32 {`: `RIGHT.lock()` is taken while `LEFT.lock()` is held
  in `pub fn right_then_left() -> u32 {`: `LEFT.lock()` is taken while `RIGHT.lock()` is held
lock-order cycle over ["balance", "history"]
  in `pub fn deposit(&self, amount: u64) {`: `self.history.lock()` is taken while `self.balance.lock()` is held
  in `pub fn audit(&self) -> u64 {`: `self.balance.lock()` is taken while `self.history.lock()` is held
not ordered (UntracedLock): `lock.lock()`
the guard `left` of `LEFT.lock()` is held across an await
```

The calls it makes:

```rust
use libcpg::rustfacts::{
    join_call_resolutions, join_lock_acquisitions, lock_order_with_facts, JoinRefusal,
    LockOrderReport, RustUseFacts,
};
use libcpg::CodePropertyGraph;

fn lock_order(cpg: &CodePropertyGraph, facts: &RustUseFacts) -> Result<LockOrderReport, JoinRefusal> {
    let locks = join_lock_acquisitions(cpg, facts)?;
    let calls = join_call_resolutions(cpg, facts)?;
    lock_order_with_facts(cpg, facts, &locks, &calls)
}
```

Unlike the refinements above, this consumer **adds** findings. They are
returned in a `LockOrderReport` that names its compilation; nothing is
written to the graph, and `communication_deadlocks` returns what it
returned before.

### A guard held across an await

While an async body is suspended at an `.await`, a `std::sync` guard it
holds stays locked. Every other task that wants the lock blocks its
whole thread, and if the suspended body needs one of those threads to be
resumed, nothing proceeds. `guards_stored_across_suspensions` lists such
guards. A guard is listed at a suspension when both hold:

```math
\text{stored}(g, s) \ \land\ a \le s < r
```

where `` $`\text{stored}(g, s)`$ `` says the compiler lays the guard
variable out in the future's state at suspension `` $`s`$ ``
([what an await keeps](#what-an-await-keeps)), and `` $`a`$ `` and
`` $`r`$ `` bound the hold as above. Both are needed: the compiler also
stores a variable whose value was moved away before the await, and a
byte position alone does not say which variables the state keeps.

In the fixture, `held_across_await` is listed and
`released_before_await`, whose guard lives in an inner block that ends
before the await, is not.

### What this family does not carry

- **Other lock libraries.** Only `std::sync::Mutex` and `RwLock`. A
  `tokio` or `parking_lot` lock is not a candidate.
- **Locks in local variables and parameters.** They are reported as
  untraced and are never ordered.
- **Which instance.** Two values of one struct type share the identity
  of a field, so taking `a.left` then `b.left` looks like re-locking.
- **`try_lock`, `Condvar`, and re-locking a lock already held.** Not
  reported.
- **The rest of the statement of a temporary guard.** In
  `f(LEFT.lock().unwrap().clone(), RIGHT.lock().unwrap().clone())` both
  temporaries live to the end of the statement; the order between them
  is not seen.
- **A guard that is moved and still held.** A hold ends at the first
  move of the guard variable, so a guard passed to another function or
  stored in a struct is treated as released there.
- **Paths.** Steps are ordered by byte position, not along control
  flow. Code that is written earlier but runs later, such as the top of
  a loop on its next iteration, is not seen as running under a lock
  taken further down.
- **Which functions run concurrently.** Any two functions are assumed
  able to; a candidate between two functions that never overlap is a
  false positive.
- **Locks declared in another file.** Listed as `LockDeclaredElsewhere`.

## How completely a file was joined

Every join attaches the facts it can to graph nodes and lists the rest as
compiler-only. `reconcile` runs the joins of one fact file against one
graph and reports, for each family, how many facts are attached and why
each of the others is not. It attaches nothing itself and never guesses a
node.

![From the joins to one report per family](../../diagrams/rust-facts-reconciliation.svg)

A fact that is not attached has one of two reasons:

| Reason | Meaning | Typical cause |
|---|---|---|
| `NoNode` | no node of the graph has the fact's byte range | the text is inside a macro call, which the parser keeps as tokens and not as expressions, or was generated by the compiler |
| `NotJoinable` | a node has that range, but the family's join did not accept it | the node is of another kind, several candidates compete, or the graph has no relation there to pair with |

For a family with `$`n`$` facts of which the join left the set
`$`U`$` compiler-only, and with `$`h(f)`$` meaning "some node has the
range of fact `$`f`$`":

```math
\mathit{no\_node} = \{f \in U : \lnot h(f)\},\quad
\mathit{not\_joinable} = \{f \in U : h(f)\},\quad
\mathit{attached} = n - |U|
```

```rust
use libcpg::rustfacts::{reconcile, FactFamily, JoinRefusal, RustUseFacts};
use libcpg::CodePropertyGraph;

/// The share of place-use facts that reached a graph node.
fn place_use_coverage(
    cpg: &CodePropertyGraph,
    facts: &RustUseFacts,
) -> Result<(usize, usize), JoinRefusal> {
    let report = reconcile(cpg, facts)?;
    let uses = report
        .family(FactFamily::PlaceUses)
        .expect("every family is reported");
    Ok((uses.attached(), uses.facts))
}
```

On the fixture `tests/fixtures/rust-facts/reconcile.rs`:

| Family | Joined by | Facts | Attached | No node | Not joinable |
|---|---|---|---|---|---|
| `PlaceUses` | the range of the used expression | 26 | 6 | 1 | 19 |
| `StorageAndDrops` | the range of the variable's binding | 76 | 75 | 0 | 1 |
| `Calls` | the range of the call expression | 14 | 9 | 5 | 0 |
| `VariableTypes` | the range of the variable's binding | 17 | 16 | 0 | 1 |
| `Captures` | the ranges of the closure and of the captured variable's binding | 2 | 1 | 1 | 0 |
| `Suspensions` | the end of the await expression | 4 | 3 | 1 | 0 |
| `StoredVariables` | the range of the variable's binding | 6 | 6 | 0 | 0 |
| `Loans` | the range of the borrow expression | 12 | 11 | 1 | 0 |

The one place use without a node is `pair.right` in
`vec![copied, pair.right.len()]`. The nineteen that are not joinable have
a node but no ownership relation of the graph to pair with: uses of whole
variables (those are the [site facts](#join)), operands of arithmetic, and
the closure expression. The one event that is not joinable belongs to the
pattern of a `for` loop, and so does the one variable type. The five calls
without a node are all written inside `vec![..]` or `assert!(..)`, for
example `pair.right.len()` and `items.len()`: for those the compiler knows
which definition is reached, and the graph has no call node to say it
about.

Two families are joined by something other than one range. A capture is
joined by two, the closure and the binding of the captured variable, and
has no node when either has none: the closure `|| text.len()` written
inside `vec![..]` is the one such capture. A suspension is joined to the
await expression that ends where it ends, and has no node when no await
expression ends there: `assert!(leaf().await == 1, "one")` suspends, and
the graph has no await expression for it. An analysis that looks for
awaits in the graph alone misses that suspension; the report says so.
Every variable a suspension keeps is attached. The one loan without a
node is the receiver borrow of `pair.right.len()` inside `vec![..]`.

The report counts facts; it is not a verdict about the code. A family
with no facts is complete because nothing was left unattached, and says
nothing else: a file without loan facts has not been shown free of
borrow conflicts. In total 127 of the fixture's 157 facts are attached.

The report is valid for one compilation and one graph. It is refused, not
partially filled, when the graph does not carry the source text the facts
describe.

## Holding facts for many files

A caller that analyses many files keeps one `FactStore`. It has two indexes,
`sites` and `control`, each a `UnitIndex` over values that ingestion accepted.

```rust
use libcpg::rustfacts::{FactStore, RustFacts};

fn remember(store: &mut FactStore, facts: RustFacts) -> bool {
    // `false` when these exact facts for this exact text are already stored.
    store.sites.insert(facts)
}

fn facts_for(store: &FactStore, source: &[u8]) -> usize {
    // Every stored compilation of exactly this text; empty if it was edited.
    store.sites.lookup(source).len()
}
```

An entry is identified by two digests: the compiled text and the fact bytes.
The same text can therefore hold several compilations (different compiler
arguments or target), and `lookup` returns all of them ordered by fact
digest. `lookup` hashes the text it is given and returns a unit only when the
unit describes that text exactly, so a store cannot hand out stale facts: an
edited file simply finds nothing. The store does no I/O.

## Which analyses benefit

[The consumer map](consumer-map.md) lists, for each existing analysis, which
fact family can change its result, whether that family exists yet, and what a
user would see change.

Most refinements have the same shape. The syntactic analysis runs
unchanged. Its findings are then split: a finding is set aside only when
a compiler fact attached to a graph node contradicts the assumption the
finding rested on, and it is returned with that reason. Nothing is added
on the strength of a missing fact.

![The syntactic analysis runs unchanged; its findings are split by compiler facts into those that remain and those set aside with a reason](../../diagrams/rust-facts-consumer-refinements.svg)

| Analysis | Assumption a fact can contradict | Set aside by |
|---|---|---|
| `borrow_check` | an operand whose type is unknown is moved | a Copy fact for the operand |
| `borrow_check` | a method call moves its receiver | [a borrow fact for the receiver](#a-use-after-a-call-that-only-borrowed-its-receiver) |
| `borrow_check` | a borrow lasts to the end of its scope | [a loan that is over](#a-borrow-that-ended-around-a-loop) |
| `borrow_check` | a use of a field uses the whole variable | [facts on different fields](#moves-of-different-fields) |
| `analyze_effects` | a call enters the one function of the file that has its name, and no function when two have it | [the compiler's resolution of the call](#summaries-over-the-compiler-resolved-call-graph); both summaries are returned |
| `analyze_missing_authz` | two calls are the same check only if their callees are spelled alike | [a condition of the same shape, once calls are named by their resolved definitions, on whose true branch the site lies](#an-authorization-check-reached-through-another-receiver) |

One consumer has a different shape. On Rust the lock-order analysis has
no syntactic findings to split, so
[`lock_order_with_facts`](#which-locks-are-taken-and-in-what-order)
builds its input from the facts and **adds** findings. They are returned
in a report that names its compilation, and the graph and the syntactic
result are left as they were.

## Use

The calls below are the ones `examples/rust_facts_refine.rs` makes; that
example is compiled by the test suite and runs on the committed fixture:

```rust
use libcpg::rustfacts::{
    borrow_check_with_facts, ingest_published, join_sites, IngestPolicy, WireLimits,
};
use libcpg::{borrow_check, CodePropertyGraph, CpgBuilder, Language, NodeId, TreeSitterCpgBuilder};

fn refined_findings(
    fact_file: &[u8],
    source: &str,
    label: &str,
    expected_worker_sha256: [u8; 32],
    function_in: impl Fn(&CodePropertyGraph) -> NodeId,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let policy = IngestPolicy {
        expected_worker_sha256,
        limits: WireLimits::local_test(),
    };
    let facts = ingest_published(fact_file, source.as_bytes(), label, &policy)?;
    let cpg = TreeSitterCpgBuilder::new()
        .build(source, Language::Rust)?
        .with_source_code(source);
    let join = join_sites(&cpg, &facts)?;
    let function = function_in(&cpg);
    let before = borrow_check(&cpg, function)?;
    let after = borrow_check_with_facts(&cpg, function, &join)?;
    Ok((before.len(), after.violations().len()))
}
```

Run on the committed fixture, the example prints:

```text
3 facts matched, 0 compiler-only, 0 source-only
clone: 0 finding(s) from syntax, 0 after 0 compiler Copy fact(s)
copy_then_reuse: 1 finding(s) from syntax, 0 after 2 compiler Copy fact(s)
move_once: 0 finding(s) from syntax, 0 after 0 compiler Copy fact(s)
```

### Producing a fact file

Build `rust-facts/driver-cli` with the pinned toolchain `nightly-2026-09-03`
and run it as `libcpg-rust-fact-cli --publish SOURCE.rs PRIVATE_OUTPUT_DIR`.
The driver publishes only inside the resource-limited systemd service profile
described in the [driver README](../../../rust-facts/driver/README.md), and
it refuses otherwise. Three points matter to a consumer:

- `label` is the canonical absolute path of the file the driver compiled.
- `expected_worker_sha256` is the SHA-256 of the driver executable.
- The driver accepts one self-contained source file. It refuses files that
  declare modules, use `derive` or other macros that expand items, or need
  other crates. Facts are therefore available for such files only.

## Trust boundary

| Guarantee | Basis |
|---|---|
| The facts were written for exactly this source text | receipt source digest and canonical decode against the caller's bytes |
| The facts were written by a program with the expected digest | receipt worker digest; the caller chooses which digest to trust |
| A fact is used only at the node for the same use | exact, two-sided-unique byte range, on identical source text |
| A refinement only removes a finding the compiler contradicts | refinement rule, below |

The receipt is not a signature. A caller that takes the expected driver
digest from an untrusted place gets no producer guarantee. The digests are
SHA-256 ([FIPS 180-4](https://doi.org/10.6028/NIST.FIPS.180-4)).

A refined result says what holds for one compilation: one compiler build,
target, and set of arguments. It is not a statement about other
configurations of the same source.

## Verification

Each step has a Rocq model, and every model invariant has a same-named
property test that compares the production code with an independently
written statement of the invariant.

| Model | Invariants | Property tests |
|---|---|---|
| [`RustFactsReceipt.v`](../../../formal/rocq/RustFactsReceipt.v) | R0–R4: the check accepts exactly the valid receipts | `rust-facts/wire/tests/receipt.rs` |
| [`RustFactsIngest.v`](../../../formal/rocq/RustFactsIngest.v) | I0–I4: facts exist only when every gate holds, and are bound to the caller's source | `src/rustfacts/tests.rs` |
| [`RustFactsSiteJoin.v`](../../../formal/rocq/RustFactsSiteJoin.v) | J0–J5: partial one-to-one map, order independence, collisions only remove matches, other source matches nothing | `src/rustfacts/join_tests.rs` |
| [`RustFactsPcgRefinement.v`](../../../formal/rocq/RustFactsPcgRefinement.v) | P0–P5: only removals, each removal justified by a Copy fact, identity without Copy facts, surviving moves keep their issue, borrows untouched | `src/rustfacts/refine_tests.rs` |
| [`RustFactsControlSummary.v`](../../../formal/rocq/RustFactsControlSummary.v) | K0–K5: exact counts, the no-unwind claim is sound and complete, call classes partition the terminators, order independence, no summary for an unmatched function | `src/rustfacts/control_tests.rs` |
| [`RustFactsStore.v`](../../../formal/rocq/RustFactsStore.v) | S0–S5: a lookup returns exactly the inserted compilations of the queried text, insertion is idempotent and order-independent, unknown text finds nothing, entries are distinct | `src/rustfacts/store_tests.rs` |
| [`RustFactsUseWire.v`](../../../formal/rocq/RustFactsUseWire.v) | W0–W5: the place-use row layout and acceptance rule | `rust-facts/wire/tests/uses.rs` |
| [`RustFactsPlaceUse.v`](../../../formal/rocq/RustFactsPlaceUse.v) | U0–U7: the driver's admission rules for place uses, events and captures, and the per-body count | `rust-facts/driver/tests/place_use.rs` |
| [`RustFactsUseJoin.v`](../../../formal/rocq/RustFactsUseJoin.v) | T0–T9: admission, the field-path pairing condition, one-to-one pairing, only a matched field Copy marks an operand copied, other text matches nothing, disjoint paths do not overlap, refutation needs one local, receiver-mode rule | `src/rustfacts/uses_tests.rs` |
| [`RustFactsEventWire.v`](../../../formal/rocq/RustFactsEventWire.v) | E0–E7: the event, capture and suspension row layouts and acceptance rules | `rust-facts/wire/tests/events.rs` |
| [`RustFactsLifetimes.v`](../../../formal/rocq/RustFactsLifetimes.v) | L0–L3: event admission, each event in exactly one list, a lifetime holds exactly the events of its binding, other text matches nothing | `src/rustfacts/lifetimes_tests.rs` |
| [`RustFactsClosures.v`](../../../formal/rocq/RustFactsClosures.v) | C0–C5: capture and suspension admission, a capture is attached or compiler-only, the in-scope rule, the listed variables are exactly those in scope, other text matches nothing | `src/rustfacts/closures_tests.rs` |
| [`RustFactsResolutionWire.v`](../../../formal/rocq/RustFactsResolutionWire.v) | V0–V7: the call, candidate and variable-type row layouts and acceptance rules; candidates numbered without gaps; one ledger per body | `rust-facts/wire/tests/resolution.rs` |
| [`RustFactsResolution.v`](../../../formal/rocq/RustFactsResolution.v) | D0–D5: the driver's classification of a call from the compiler's selection, the completeness flag, undecided types, every emitted row obeys the rules of its kind | `rust-facts/driver/tests/resolution.rs` |
| [`RustFactsCallJoin.v`](../../../formal/rocq/RustFactsCallJoin.v) | G0–G5: each call gets exactly its own candidates, an exact call is one definition or elsewhere, a list is complete only when flagged and fully located, the located definition is the smallest containing one, only a definite answer is reported as not `Send` | `src/rustfacts/resolution_tests.rs` |
| [`RustFactsLoanWire.v`](../../../formal/rocq/RustFactsLoanWire.v) | B0–B6: the loan and stored-variable row layouts and acceptance rules; a range outside the live extent is outside the borrow; only a two-phase loan is activated; one ledger per body; unique keys | `rust-facts/wire/tests/loans.rs` |
| [`RustFactsLoans.v`](../../../formal/rocq/RustFactsLoans.v) | N0–N6: which loans the driver reports, the live points are exactly those reachable without entering an out-of-scope point, the extent contains the borrow and every live range, every emitted row obeys the wire rules | `rust-facts/driver/tests/loans.rs` |
| [`RustFactsLockWire.v`](../../../formal/rocq/RustFactsLockWire.v) | A0–A6: the lock-acquisition row layout and acceptance rule; a traced lock has a definition hash and an untraced one has none; a file without lock frames decodes as not reported; one ledger per body | `rust-facts/wire/tests/locks.rs` |
| [`RustFactsLocks.v`](../../../formal/rocq/RustFactsLocks.v) | R0–R4: only an inherent method of `Mutex` or `RwLock` is a candidate, `lock` and `write` are exclusive and `read` is shared, the lock and the guard are traced within the step bound, every emitted row obeys the wire rule | `rust-facts/driver/tests/locks.rs` |
| [`RustFactsLockOrder.v`](../../../formal/rocq/RustFactsLockOrder.v) | O0–O6: admission agrees with the wire, a hold ends at the first move or else the last drop, an acquire precedes its own release, a lock released where another is acquired is not held with it, only a lock that is a graph node is ordered, a guard is held at a suspension only when stored inside its hold, other text is refused | `src/rustfacts/locks_tests.rs` |
| [`RustFactsLoanJoin.v`](../../../formal/rocq/RustFactsLoanJoin.v) | H0–H6: admission agrees with the wire, a finding is refuted exactly when every loan of the earlier borrow is over, no fact refutes nothing, a refuted later borrow shares no byte with a live extent, nothing is lost in the split, every fact is attached or compiler-only, different fields overlap in neither direction | `src/rustfacts/loans_tests.rs` |
| [`RustFactsAuthzRefute.v`](../../../formal/rocq/RustFactsAuthzRefute.v) | Z0–Z7: nothing is added and order is kept, a finding is set aside only when every witness of every expected guard is covered, a guard with an uncomparable node or no resolved call is never covered, without a guard at the site nothing is covered, more guards at the site never uncover a guard, a finding that expects no guard remains, a covered guard has exactly the shape of a guard at the site, a parameter is proved only when every condition holds | `src/rustfacts/authz_tests.rs` |
| [`RustFactsCancellation.v`](../../../formal/rocq/RustFactsCancellation.v) | Y0–Y4: every row has a stored fact and a type fact in the suspending body, a type that needs no drop is never listed, without stored or type facts nothing is listed, every stored variable that may need drop is listed, another fact never removes a row | `src/rustfacts/cancellation_tests.rs` |
| [`RustFactsReceiverRefute.v`](../../../formal/rocq/RustFactsReceiverRefute.v) | X0–X4: nothing is added and order is kept, a finding is set aside only for a borrowed receiver that is the place, a missing fact or a receiver taken by value never refutes, a finding of another kind remains, splitting what remains sets nothing more aside | `src/rustfacts/receivers_tests.rs` |
| [`RustFactsReconcile.v`](../../../formal/rocq/RustFactsReconcile.v) | M0–M5: every fact is counted once, a fact has no node exactly when no node has its range, the two lists split the compiler-only facts, a family is complete exactly when nothing is compiler-only, totals are sums, a fact joined by two ranges has a node exactly when both do | `src/rustfacts/reconcile_tests.rs` |
| [`RustFactsCallGraph.v`](../../../formal/rocq/RustFactsCallGraph.v) | F0–F5: a call without a fact keeps its callee, an override says what the compiler said, a changed edge comes from an overridden call, every composed callee is an edge of the call graph, no overrides change nothing, other text is refused | `src/rustfacts/callgraph_tests.rs` |
| [`RustFactsChildScan.v`](../../../formal/rocq/RustFactsChildScan.v) | Q0–Q2: the supervisor's child-process list comes only from a stable scan, within a bound | `rust-facts/driver/src/publication.rs` |

End-to-end tests ingest a fact file published by the real pinned driver
(`tests/fixtures/rust-facts/`), join it to the parser-built graph, and check
that the false finding disappears while the genuine move is unchanged.

```sh
scripts/verify-rust-facts-formal.sh
cargo test --locked --features rust-facts,lang-rust --lib rustfacts
cargo run --locked --example rust_facts_refine --features rust-facts,lang-rust
cargo run --locked --example rust_facts_lock_order --features rust-facts,lang-rust
```

The script fails if a model declaration depends on an assumption or if an
invariant has no same-named property test.

## Checking the component

One command checks everything the component claims:

```sh
scripts/verify-rust-facts.sh            # wire crate, formal models, libcpg feature
scripts/verify-rust-facts.sh --driver   # also the compiler driver (needs nightly-2026-09-03)
```

| Step | What it runs | What a pass means |
|---|---|---|
| `wire-test`, `wire-clippy` | the compiler-free wire crate on stable Rust | the wire and receipt codecs accept and refuse what their models say |
| `formal` | `scripts/verify-rust-facts-formal.sh` | every Rocq model compiles with no assumptions, is re-checked by `coqchk`, and each of its invariants has a same-named property test and a production anchor |
| `feature-test` | `cargo test --features rust-facts,lang-rust --lib rustfacts` | ingestion, the joins, the refinement and the control summary hold on generated inputs and on fact files published by the real driver |
| `example`, `example-pipeline`, `example-lock-order` | `examples/rust_facts_refine.rs`, `rust_facts_pipeline.rs`, `rust_facts_lock_order.rs` | the worked examples run end to end |
| `driver-test`, `driver-clippy` | the driver suite on its pinned compiler | the producer still emits what the wire contract describes |

The `feature-test` step includes the facts side of the
[differential controls](controls.md), which compare the facts with
rustc's borrow checker, CodeQL, Prusti and a real cancellation; their
tool side is `scripts/rust_facts_controls.py all`.

Build output goes to `target/verification/rust-facts` (override with
`RUST_FACTS_TARGET`). The `formal` step is also a gate of `scripts/verify.sh`.

### Where each part lives

| Part | Location |
|---|---|
| Wire and receipt formats | [`rust-facts/wire`](../../../rust-facts/wire/README.md) |
| Compiler driver | [`rust-facts/driver`](../../../rust-facts/driver/README.md) |
| libcpg side (ingest, join, refine, control, call resolution, loans, lock order, reconciliation report) | `src/rustfacts/` |
| Formal models | `formal/rocq/RustFacts*.v` |
| Real driver output used in tests | `tests/fixtures/rust-facts/` |
| Which analyses benefit | [consumer map](consumer-map.md) |
| Independent tools asked to confirm the facts | [differential controls](controls.md) |
| Time per step, stack and resource bounds | [performance](performance.md) |
| Supported inputs, threats and open findings | [compatibility and security](compatibility-and-security.md) |
| How to use it from another project, and release evidence | [integration guide and release record](release.md) |
