From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The driver's lock pass. A candidate is a call the compiler resolved to
    an inherent method of a standard-library lock type. This model states
    which candidates are emitted, how the lock is named by walking back
    from the receiver through single assignments, how the guard variable
    is found by walking forward through moves, and that every emitted row
    obeys the wire rules of [RustFactsLockWire].

    Primitives: 1 mutex, 2 reader-writer lock. Modes: 1 exclusive,
    2 shared. Resource kinds: 1 static, 2 field, 3 untraced.

    PROPERTY R0 prop_r0_an_acquisition_is_emitted_exactly_when_it_waits_for_the_lock_in_user_text ANCHOR classify_lock
    PROPERTY R1 prop_r1_a_named_lock_ends_a_chain_of_aliases_from_the_receiver ANCHOR trace_resource
    PROPERTY R2 prop_r2_a_chain_longer_than_the_cap_is_untraced ANCHOR trace_resource
    PROPERTY R3 prop_r3_the_guard_variable_is_the_first_variable_the_guard_is_moved_into ANCHOR trace_guard
    PROPERTY R4 prop_r4_every_emitted_row_obeys_the_wire_rules ANCHOR lock_row *)

Inductive Method := Lock | Read | Write | Other.

Definition classify (span_bounded : bool) (primitive : nat) (method : Method) : option nat :=
  if span_bounded then
    match primitive, method with
    | 1, Lock => Some 1
    | 2, Write => Some 1
    | 2, Read => Some 2
    | _, _ => None
    end
  else None.

(** R0: a candidate is emitted exactly when its span is user text and it
    is [Mutex::lock], [RwLock::write] (both exclusive) or [RwLock::read]
    (shared). *)
Theorem an_acquisition_is_emitted_exactly_when_it_waits_for_the_lock_in_user_text :
  forall span_bounded primitive method mode,
  classify span_bounded primitive method = Some mode <->
  span_bounded = true /\
  ((primitive = 1 /\ method = Lock /\ mode = 1) \/
   (primitive = 2 /\ method = Write /\ mode = 1) \/
   (primitive = 2 /\ method = Read /\ mode = 2)).
Proof.
  intros span_bounded primitive method mode. unfold classify. split.
  - destruct span_bounded; [| discriminate].
    destruct primitive as [| [| [| more]]]; destruct method; intro emitted;
      try discriminate; injection emitted as <-; split; auto.
  - intros [-> [(-> & -> & ->) | [(-> & -> & ->) | (-> & -> & ->)]]]; reflexivity.
Qed.

(** Where the value of a local comes from. *)
Inductive Origin :=
  | Alias (next : nat)
  | Static (resource : nat)
  | Field (resource : nat)
  | Opaque.

Inductive Resource :=
  | TracedStatic (resource : nat)
  | TracedField (resource : nat)
  | Untraced.

(** The walk looks at [fuel] locals at most. *)
Fixpoint trace (fuel : nat) (origin : nat -> Origin) (local : nat) : Resource :=
  match fuel with
  | 0 => Untraced
  | S less =>
      match origin local with
      | Alias next => trace less origin next
      | Static resource => TracedStatic resource
      | Field resource => TracedField resource
      | Opaque => Untraced
      end
  end.

(** [aliases origin count first last]: [last] is reached from [first]
    through [count] alias steps. *)
Inductive aliases (origin : nat -> Origin) : nat -> nat -> nat -> Prop :=
  | aliases_here : forall local, aliases origin 0 local local
  | aliases_step : forall count first next last,
      origin first = Alias next ->
      aliases origin count next last ->
      aliases origin (S count) first last.

(** R1: a lock is named only when fewer than [fuel] alias steps lead from
    the receiver to a local whose origin is that static or that field. *)
Theorem a_named_lock_ends_a_chain_of_aliases_from_the_receiver :
  forall fuel origin start,
  match trace fuel origin start with
  | TracedStatic resource =>
      exists count last, count < fuel /\ aliases origin count start last /\
        origin last = Static resource
  | TracedField resource =>
      exists count last, count < fuel /\ aliases origin count start last /\
        origin last = Field resource
  | Untraced => True
  end.
Proof.
  induction fuel as [| less hypothesis]; intros origin start; simpl; [exact I |].
  destruct (origin start) as [next | resource | resource |] eqn:found.
  - specialize (hypothesis origin next).
    destruct (trace less origin next) as [resource | resource |]; [| | exact I];
      destruct hypothesis as (count & last & bound & chain & ends);
      exists (S count), last; (split; [lia | split; [| exact ends]]);
      apply aliases_step with (next := next); assumption.
  - exists 0, start. split; [lia | split; [apply aliases_here | exact found]].
  - exists 0, start. split; [lia | split; [apply aliases_here | exact found]].
  - exact I.
Qed.

(** R2: when [fuel] alias steps lead away from the receiver, the walk
    names nothing. A chain as long as the cap, and a cycle of aliases, are
    both such chains. *)
Theorem a_chain_longer_than_the_cap_is_untraced : forall fuel origin start last,
  aliases origin fuel start last ->
  trace fuel origin start = Untraced.
Proof.
  induction fuel as [| less hypothesis]; intros origin start last chain; [reflexivity |].
  inversion chain as [| count first next final step rest]; subst. simpl. rewrite step.
  apply hypothesis with (last := last). exact rest.
Qed.

(** The converse bound: a chain of fewer than [fuel] aliases that ends at
    a static is traced to it. *)
Theorem a_chain_within_the_cap_is_traced : forall fuel origin count start last resource,
  count < fuel ->
  aliases origin count start last ->
  origin last = Static resource ->
  trace fuel origin start = TracedStatic resource.
Proof.
  induction fuel as [| less hypothesis]; intros origin count start last resource bound chain ends;
    [lia |].
  inversion chain as [local | fewer first next final step rest]; subst; simpl.
  - rewrite ends. reflexivity.
  - rewrite step. apply hypothesis with (count := fewer) (last := last); [lia | exact rest | exact ends].
Qed.

(** What becomes of the guard a local holds. *)
Inductive Holder :=
  | UserVariable
  | MovedTo (next : nat)
  | Temporary.

Fixpoint guard (fuel : nat) (holder : nat -> Holder) (local : nat) : option nat :=
  match fuel with
  | 0 => None
  | S less =>
      match holder local with
      | UserVariable => Some local
      | MovedTo next => guard less holder next
      | Temporary => None
      end
  end.

Inductive moves (holder : nat -> Holder) : nat -> nat -> nat -> Prop :=
  | moves_here : forall local, moves holder 0 local local
  | moves_step : forall count first next last,
      holder first = MovedTo next ->
      moves holder count next last ->
      moves holder (S count) first last.

(** R3: the guard variable is a variable, and is reached from the call's
    destination through fewer than [fuel] moves. Every local on the way is
    one the guard is moved out of, so none of them is a variable: the
    result is the first variable the guard reaches. *)
Theorem the_guard_variable_is_the_first_variable_the_guard_is_moved_into :
  forall fuel holder start variable,
  guard fuel holder start = Some variable ->
  holder variable = UserVariable /\
  exists count, count < fuel /\ moves holder count start variable.
Proof.
  induction fuel as [| less hypothesis]; intros holder start variable found; [discriminate |].
  simpl in found. destruct (holder start) as [| next |] eqn:here; [| | discriminate].
  - injection found as <-. split; [exact here |]. exists 0. split; [lia | apply moves_here].
  - destruct (hypothesis holder next variable found) as (is_variable & count & bound & chain).
    split; [exact is_variable |]. exists (S count). split; [lia |].
    apply moves_step with (next := next); assumption.
Qed.

Theorem a_local_the_guard_leaves_is_not_a_variable : forall holder count first last,
  moves holder (S count) first last -> holder first <> UserVariable.
Proof.
  intros holder count first last chain. inversion chain as [| fewer start next final step rest]; subst.
  rewrite step. discriminate.
Qed.

(** The emitted row. A resource hash of 0 names nothing; the pair 0, 0
    stands for "no range". *)
Record Row := {
  body : nat;
  mode : nat;
  primitive : nat;
  resource_kind : nat;
  resource : nat;
  call_start : nat;
  call_end : nat;
  resource_start : nat;
  resource_end : nat;
  guard_start : nat;
  guard_end : nat
}.

Definition optional (range : option (nat * nat)) : nat * nat :=
  match range with
  | Some (first, last) => if first <? last then (first, last) else (0, 0)
  | None => (0, 0)
  end.

Inductive Named :=
  | NamedStatic (hash : nat) (declared : option (nat * nat))
  | NamedField (hash : nat) (declared : option (nat * nat))
  | Unnamed.

Definition row (row_body row_primitive row_mode : nat) (named : Named)
    (call : nat * nat) (held : option (nat * nat)) : Row :=
  let '(kind, hash, declared) :=
    match named with
    | NamedStatic hash declared => (1, hash, declared)
    | NamedField hash declared => (2, hash, declared)
    | Unnamed => (3, 0, None)
    end in
  let '(kind, hash, declared) :=
    if hash =? 0 then (3, 0, None) else (kind, hash, declared) in
  Build_Row row_body row_mode row_primitive kind hash (fst call) (snd call)
    (fst (optional declared)) (snd (optional declared))
    (fst (optional held)) (snd (optional held)).

(** The wire's per-row rule, as in [RustFactsLockWire]. *)
Definition optional_range (source_bytes first last : nat) : bool :=
  ((first =? 0) && (last =? 0)) || ((first <? last) && (last <=? source_bytes)).

Definition valid (bodies source_bytes : nat) (candidate : Row) : bool :=
  (body candidate <? bodies)
  && (((primitive candidate =? 1) && (mode candidate =? 1))
      || ((primitive candidate =? 2) && ((mode candidate =? 1) || (mode candidate =? 2))))
  && ((((resource_kind candidate =? 1) || (resource_kind candidate =? 2))
        && negb (resource candidate =? 0)
        && optional_range source_bytes (resource_start candidate) (resource_end candidate))
      || ((resource_kind candidate =? 3)
        && (resource candidate =? 0) && (resource_start candidate =? 0)
        && (resource_end candidate =? 0)))
  && (call_start candidate <? call_end candidate)
  && (call_end candidate <=? source_bytes)
  && optional_range source_bytes (guard_start candidate) (guard_end candidate).

Definition within (source_bytes : nat) (range : option (nat * nat)) : Prop :=
  match range with
  | Some (_, last) => last <= source_bytes
  | None => True
  end.

Lemma an_optional_range_is_accepted : forall source_bytes range,
  within source_bytes range ->
  optional_range source_bytes (fst (optional range)) (snd (optional range)) = true.
Proof.
  intros source_bytes [[first last] |] inside; unfold optional, optional_range; simpl; [| reflexivity].
  destruct (first <? last) eqn:non_empty; simpl; [| reflexivity].
  rewrite non_empty. simpl in inside. apply Nat.leb_le in inside. rewrite inside.
  apply orb_true_r.
Qed.

Definition declared_of (named : Named) : option (nat * nat) :=
  match named with
  | NamedStatic _ declared | NamedField _ declared => declared
  | Unnamed => None
  end.

(** R4: the row of an emitted acquisition is accepted by the wire rule,
    whatever the scan found, as long as its ranges lie in the source. *)
Theorem every_emitted_row_obeys_the_wire_rules :
  forall bodies source_bytes row_body row_primitive method row_mode named call held,
  classify true row_primitive method = Some row_mode ->
  row_body < bodies ->
  fst call < snd call <= source_bytes ->
  within source_bytes (declared_of named) ->
  within source_bytes held ->
  valid bodies source_bytes (row row_body row_primitive row_mode named call held) = true.
Proof.
  intros bodies source_bytes row_body row_primitive method row_mode named call held
    emitted in_file [non_empty in_source] declared_inside held_inside.
  apply an_acquisition_is_emitted_exactly_when_it_waits_for_the_lock_in_user_text in emitted.
  destruct emitted as [_ shape].
  assert (mode_fits : ((row_primitive =? 1) && (row_mode =? 1))
      || ((row_primitive =? 2) && ((row_mode =? 1) || (row_mode =? 2))) = true)
    by (destruct shape as [(-> & _ & ->) | [(-> & _ & ->) | (-> & _ & ->)]]; reflexivity).
  apply Nat.ltb_lt in in_file, non_empty. apply Nat.leb_le in in_source.
  pose proof (an_optional_range_is_accepted source_bytes held held_inside) as held_fits.
  unfold valid, row.
  destruct named as [hash declared | hash declared |]; simpl in declared_inside;
    try (destruct (hash =? 0) eqn:unnamed); simpl;
    rewrite ?in_file, ?mode_fits, ?non_empty, ?in_source, ?held_fits, ?unnamed; simpl;
    try reflexivity;
    rewrite (an_optional_range_is_accepted source_bytes declared declared_inside); reflexivity.
Qed.

Print Assumptions an_acquisition_is_emitted_exactly_when_it_waits_for_the_lock_in_user_text.
Print Assumptions a_named_lock_ends_a_chain_of_aliases_from_the_receiver.
Print Assumptions a_chain_longer_than_the_cap_is_untraced.
Print Assumptions a_chain_within_the_cap_is_traced.
Print Assumptions the_guard_variable_is_the_first_variable_the_guard_is_moved_into.
Print Assumptions a_local_the_guard_leaves_is_not_a_variable.
Print Assumptions every_emitted_row_obeys_the_wire_rules.
