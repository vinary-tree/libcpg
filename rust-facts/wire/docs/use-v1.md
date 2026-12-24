# Place-use rows (LCPGRF1 minor 1)

The site profile records a use of a whole local variable (`x`). Two things a
consumer also needs are not in it:

- a use **through a path**, such as `pair.left`, where only one field of a
  value is copied or moved;
- a **borrow**, such as `&x`, `&mut x`, or the implicit borrow of the
  receiver in `text.len()`.

This page defines how those facts are carried. The code is
[`src/uses.rs`](../src/uses.rs); the rules are modelled in
[`formal/rocq/RustFactsUseWire.v`](../../../formal/rocq/RustFactsUseWire.v).

## Terms

- **Place**: a storage location the compiler names, made of a local variable
  and a path. `pair.left` is the local `pair` followed by the path "field 0".
- **Path step**: one element of a path: a field (by index), an enum
  variant, an index, a subslice or a dereference.
- **Access**: what the statement does with the place: copy it, move out of
  it, or borrow it (shared, mutable, or two-phase mutable).
- **Two-phase mutable borrow**: the borrow the compiler creates for a
  `&mut self` receiver, as in `items.push(1)`. It is reserved first and
  activated at the call.
- **Ledger**: a per-body count of what the producer scanned, so a reader can
  tell a complete scan from a partial one.

## Where the rows live

A place-use file is an ordinary LCPGRF1 file with minor version 1. The base
format already allows a minor-1 file to carry extra frames with tags
`0x8000` and above, sorted and covered by the payload digest. This profile
defines two such tags. A minor-0 file cannot carry them, so site files and
control files are byte-for-byte unchanged.

```
┌──────────────────────── LCPGRF1 file, minor = 1 ────────────────────────┐
│ header │ INPUT… │ SOURCE │ BODY… │ SITE… │ LEDGER… │ 0x8001… │ 0x8002… │ COMMIT │
└─────────────────────────────────────────────────┬─────────┬────────────┘
                                                   │         └ one use ledger per body
                                                   └ one place-use row each
```

A published file of this profile is named `<unit identity>.use.complete`.

## Row layout

All integers are little-endian.

### Tag `0x8001`: place use, 76 bytes

| Offset | Width | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | canonical body ID, below the number of bodies |
| 4 | 4 | basic block | |
| 8 | 4 | statement index | |
| 12 | 4 | operand index | 0 in this version |
| 16 | 4 | base local | not `0xFFFFFFFF` |
| 20 | 4 | source ID | 0 |
| 24 | 8 | start byte | `start < end <= source length` |
| 32 | 8 | end byte | |
| 40 | 1 | access | 1 Copy, 2 Move, 3 shared borrow, 4 mutable borrow, 5 two-phase mutable borrow |
| 41 | 1 | path length | 0 to 8; at least 1 for Copy and Move |
| 42 | 2 | reserved | 0 |
| 44 | 8 × 4 | path | see below |

A path slot before the path length holds one **path step**:

| Value | Step | Source example |
|---|---|---|
| below `0x80000000` | field, by index | `pair.left` |
| `0x80000000 + v`, below `0xC0000000` | enum variant `v` | the `Some` in `match o { Some(x) => … }` |
| `0xFFFFFFFB` | subslice | `[_, rest @ ..]` |
| `0xFFFFFFFC` | element at a constant offset | `[first, ..]` |
| `0xFFFFFFFD` | element at a run-time index | `values[i]` |
| `0xFFFFFFFE` | dereference | `*view` |

The offsets of the two index steps and of a subslice are not carried, so a
reader must treat two such steps as possibly the same element. Every slot at
or after the path length holds `0xFFFFFFFF`.

Copy and Move rows always have a path: a transfer of a whole local belongs
to the site profile. A borrow row may have an empty path (`&x`).

No two rows of a file share the key (body, basic block, statement index,
operand index).

### Tag `0x8002`: use ledger, 32 bytes

| Offset | Width | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | exactly one ledger per body |
| 4 | 2 | version | 1 |
| 6 | 2 | reserved | 0 |
| 8 | 8 | visited | `visited = emitted + excluded` |
| 16 | 8 | emitted | number of place-use rows of this body |
| 24 | 8 | excluded | candidates counted but not emitted |

## Acceptance

With `$`B`$` the number of bodies and `$`n`$` the source length, `decode`
returns rows only when the underlying file is canonical for the caller's
source, has minor version 1, carries no other extension tag, and:

```math
\begin{aligned}
& \forall r:\ \mathrm{valid}(r, B, n), \\
& \forall r \ne r':\ \mathrm{key}(r) \ne \mathrm{key}(r'), \\
& \forall b < B:\ \text{exactly one ledger } l_b, \quad
  \mathrm{visited}(l_b) = \mathrm{emitted}(l_b) + \mathrm{excluded}(l_b), \quad
  \mathrm{emitted}(l_b) = |\{r : \mathrm{body}(r) = b\}| .
\end{aligned}
```

A row that fails a rule is `Malformed`; a missing or non-closing ledger is
`Incomplete`; a minor-0 file or an unknown tag is `UnsupportedSchema`.

## What is not carried

Index, slice and enum-variant path steps, paths longer than eight steps, raw
pointer creation, and compiler-internal borrow kinds are not emitted. The
producer counts each as `excluded`, so the ledger still closes and a reader
can see that something was left out.

## Checks

| Invariant | Meaning | Property test (`tests/uses.rs`) |
|---|---|---|
| W0 | decoding returns exactly the encoded rows | `prop_w0_decoding_returns_exactly_the_encoded_rows` |
| W1 | a row is accepted exactly when it satisfies the row rule | `prop_w1_a_row_is_accepted_exactly_when_it_is_valid` |
| W2 | two rows with one key are refused | `prop_w2_two_rows_with_one_key_are_refused` |
| W3 | a ledger that does not close is refused | `prop_w3_a_ledger_that_does_not_close_is_refused` |
| W4 | row order does not change the bytes | `prop_w4_row_order_does_not_change_the_bytes` |
| W5 | a file without use frames is not a use file | `prop_w5_a_file_without_use_frames_is_not_a_use_file` |

A further test assembles a 76-byte row by hand and requires it to appear
once in the encoded file.

## Event frames

A file may also carry **place events**: the points where a source
variable's storage begins and ends and where it is dropped. They use two
more frame tags, after the place-use frames. The module is
`libcpg_rust_fact_wire::events`; its `decode` accepts the whole file.

| Tag | Payload | Count |
|---|---|---|
| `0x8003` | one event row, 56 bytes | any |
| `0x8004` | one event ledger, 32 bytes, same layout as the use ledger | exactly one per body |
| `0x8005` | one capture row, 64 bytes | any |
| `0x8006` | one capture ledger, 32 bytes, same layout as the use ledger | exactly one per body |
| `0x8007` | one suspension row, 24 bytes | any |

Frames appear in ascending tag order. A file with any of these frames is
refused by `uses::decode`, and a file without one event ledger and one
capture ledger per body is refused by `events::decode`.

The event ledger of a body counts its event rows **and** its suspension
rows: both are candidates found while walking the body's blocks. The
capture ledger counts the entries of the body's capture list.

### Event row (56 bytes, little-endian)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body |
| 4 | 4 | basic block | |
| 8 | 4 | position | statement index; for a drop, the number of statements in the block |
| 12 | 4 | local | not `0xFFFFFFFF` |
| 16 | 4 | source | 0 |
| 20 | 1 | kind | 1 storage live, 2 storage dead, 3 drop |
| 21 | 1 | cleanup | 1 when the block is reached only while unwinding, else 0 |
| 22 | 2 | reserved | 0 |
| 24 | 8 | start byte | `start < end <= source length` |
| 32 | 8 | end byte | |
| 40 | 8 | binding start | `start < end <= source length` |
| 48 | 8 | binding end | |

The key `(body, basic block, position)` is unique. The binding range is the
variable's name in its declaration; a reader uses it to find the variable.

A drop row is taken from MIR before drop elaboration: the variable is
dropped there only if it still holds a value.

### Capture row (64 bytes, little-endian)

A **capture** is one place that a closure or an async block takes from its
surroundings. The compiler decides, from how the closure uses the place,
whether it takes the place by value or by reference, and whether it takes
the whole variable or only a field of it.

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body: the closure's own body |
| 4 | 4 | index | position in the closure's capture list |
| 8 | 4 | source | 0 |
| 12 | 1 | mode | 1 by value, 2 shared reference, 3 unique reference, 4 mutable reference |
| 13 | 1 | path length | number of field or dereference steps from the variable to the captured place |
| 14 | 2 | reserved | 0 |
| 16 | 8 | use start | `start < end <= source length` |
| 24 | 8 | use end | |
| 32 | 8 | binding start | `start < end <= source length` |
| 40 | 8 | binding end | |
| 48 | 8 | closure start | `start < end <= source length` |
| 56 | 8 | closure end | |

The key `(body, index)` is unique. The use range is the expression inside
the closure that caused the capture; the binding range is the captured
variable's name in its declaration; the closure range is the closure
expression from its parameter list to the end of its body.

A **unique reference** (mode 3) cannot be written in source code. The
compiler uses it when a closure assigns through a captured `&mut`
reference: the closure needs exclusive access to the reference without
being allowed to change where it points.

### Suspension row (24 bytes, little-endian)

A **suspension** is a point where an async body or a generator may hand
control back to its caller and be resumed later: an `.await` or a `yield`.

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body: the suspending body |
| 4 | 4 | basic block | the block that ends with the suspension |
| 8 | 8 | start byte | `start < end <= source length` |
| 16 | 8 | end byte | |

The key `(body, basic block)` is unique. For `expr.await` the range is the
`await` keyword: the operand has been evaluated by then. For `yield expr`
it is the yield expression.

Formal model: `formal/rocq/RustFactsEventWire.v` (E0 to E7); property tests
in `tests/events.rs`.

## Call resolution and variable type frames

The same file says which definition each call reaches and what marker
traits each variable's type has. Four more frame kinds follow the capture
and suspension frames, in ascending tag order. All integers are
little-endian.

| Tag | Frame | Size | Key |
|---|---|---|---|
| `0x8008` | call resolution | 80 bytes | `(body, basic block)` |
| `0x8009` | call candidate | 48 bytes | `(body, basic block, index)` |
| `0x800A` | resolution ledger | as the other ledgers | body |
| `0x800B` | variable type | 32 bytes | `(body, local)` |

A **definition path hash** is the compiler's stable 128-bit identifier of
a function, method or closure. Sixteen zero bytes mean "no definition".

### Call resolution row (80 bytes)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body: the caller |
| 4 | 4 | basic block | the block the call ends |
| 8 | 4 | source ID | 0, the one source file |
| 12 | 1 | kind | 1 to 8, see below |
| 13 | 1 | flags | bit 0 trait method, bit 1 target in source, bit 2 candidates complete; other bits zero |
| 14 | 2 | candidates | number of candidate rows that follow for this call |
| 16 | 16 | declared | path hash of the definition named at the call |
| 32 | 16 | resolved | path hash of the one definition reached |
| 48 | 8 | call start | `start < end <= source length` |
| 56 | 8 | call end | |
| 64 | 8 | target start | range of the reached definition's name; both zero unless bit 1 is set |
| 72 | 8 | target end | |

| Kind | Name | declared | trait-method flag | resolved |
|---|---|---|---|---|
| 1 | static | set | clear | equal to declared |
| 2 | trait-impl | set | set | set, different from declared |
| 3 | trait-provided | set | set | equal to declared |
| 4 | virtual | set | set | zero |
| 5 | generic | set | set | zero |
| 6 | builtin | set | either | zero |
| 7 | indirect | zero | clear | zero |
| 8 | unresolved | set | either | zero |

Kinds 1 to 3 are **exact**; kinds 4 and 5 are **open**. Only an open call
may have candidates or the complete flag. Only an exact call may have a
target range.

### Call candidate row (48 bytes)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | the caller, as in the call row |
| 4 | 4 | basic block | as in the call row |
| 8 | 4 | index | 0, 1, 2, … within one call |
| 12 | 4 | source ID | 0 |
| 16 | 16 | definition | path hash of the candidate; not zero |
| 32 | 8 | target start | range of the candidate's name, inside the source |
| 40 | 8 | target end | |

### Variable type row (32 bytes)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body |
| 4 | 4 | local | the compiler's number for the variable |
| 8 | 4 | source ID | 0 |
| 12 | 1 | copy | 1 holds, 2 does not hold, 3 undecided |
| 13 | 1 | send | as above |
| 14 | 1 | sync | as above |
| 15 | 1 | needs drop | as above |
| 16 | 8 | declaration start | range of the variable's name where it is bound |
| 24 | 8 | declaration end | |

A row that says `copy` holds and `needs drop` holds is refused: a `Copy`
type cannot implement `Drop`.

### Rules across rows

1. Call keys are unique, and so are variable keys.
2. The candidates of a call are numbered from 0 without gaps, and their
   number equals the call's candidate count.
3. A candidate whose key names no call, or a call that is not open, is
   refused.
4. Each body has exactly one resolution ledger. Its candidate count is the
   number of call terminators and user variables the driver saw in that
   body, and equals emitted plus excluded; its emitted count equals the
   number of call rows plus variable type rows of the body.

Formal model: `formal/rocq/RustFactsResolutionWire.v` (V0 to V7); property
tests in `tests/resolution.rs`.

## Loan frames

Three further extension frames carry what the borrow checker computed.
They follow the resolution frames in ascending tag order. Terms: a
**loan** is one borrow as the borrow checker sees it; its **live extent**
is the smallest byte range containing the borrow expression and every
user-written statement at which the loan is live; a **stored variable** is
one a suspension keeps in the state of its async body.

| Tag | Frame | Size |
|---|---|---|
| `0x800C` | loan | 48 |
| `0x800D` | stored variable | 48 |
| `0x800E` | loan ledger | as the other ledgers |

### Loan (`0x800C`)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body |
| 4 | 4 | loan | the borrow checker's number for the loan in that body |
| 8 | 4 | source ID | 0 |
| 12 | 1 | kind | 1 shared, 2 mutable, 3 two-phase mutable, 4 unique |
| 13 | 1 | flags | bit 0 live at a suspension, bit 1 live at return, bit 2 activated; no other bit |
| 14 | 2 | padding | 0 |
| 16 | 8 | borrow start | non-empty range of the borrow expression, inside the source |
| 24 | 8 | borrow end | |
| 32 | 8 | live start | at most the borrow start |
| 40 | 8 | live end | at least the borrow end, at most the source length |

The activated flag is accepted only on a two-phase loan. The key of a row
is `(body, loan)`.

`Loan::is_over_in(start, end)` answers whether a byte range lies wholly
outside the live extent: `$`\mathit{end} \le \mathit{live\ start}`$` or
`$`\mathit{live\ end} \le \mathit{start}`$`.

### Stored variable (`0x800D`)

| Offset | Size | Field | Rule |
|---|---|---|---|
| 0 | 4 | body | a declared body |
| 4 | 4 | source ID | 0 |
| 8 | 4 | flags | bit 0: the compiler ignores the variable when deciding auto traits; no other bit |
| 12 | 4 | padding | 0 |
| 16 | 8 | suspension start | the range of the suspension point, as in the suspension frame |
| 24 | 8 | suspension end | |
| 32 | 8 | declaration start | range of the variable's name where it is bound |
| 40 | 8 | declaration end | |

The key of a row is `(body, suspension start, declaration start)`.

### Rules across rows

1. Loan keys are unique, and so are stored-variable keys.
2. Each body has exactly one loan ledger. Its candidate count is the number
   of loans and stored slots the driver saw in that body, and equals
   emitted plus excluded; its emitted count equals the number of loan rows
   plus stored-variable rows of the body.

Formal model: `formal/rocq/RustFactsLoanWire.v` (B0 to B6); property tests
in `tests/loans.rs`.
