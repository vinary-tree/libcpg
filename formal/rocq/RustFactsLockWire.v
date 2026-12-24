From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** A lock row records one call the compiler resolved to an acquiring
    method of a standard-library lock: which lock is taken, when the
    producer traced it, and which variable holds the guard. Lock rows
    travel as two more frame kinds of a minor-1 place-use file. This model
    states when a set of such rows is accepted.

    Modes: 1 exclusive, 2 shared. Primitives: 1 mutex, 2 reader-writer
    lock. Resource kinds: 1 static, 2 field, 3 untraced. A resource hash of
    0 names nothing. The pair of offsets 0, 0 stands for "no range".

    PROPERTY A0 prop_a0_decoding_returns_exactly_the_encoded_rows ANCHOR frames
    PROPERTY A1 prop_a1_an_acquisition_is_accepted_exactly_when_it_is_valid ANCHOR validate_lock
    PROPERTY A2 prop_a2_a_mutex_is_never_acquired_shared ANCHOR validate_lock
    PROPERTY A3 prop_a3_a_lock_is_named_exactly_when_it_is_traced ANCHOR validate_lock
    PROPERTY A4 prop_a4_a_closing_ledger_counts_every_acquisition ANCHOR check_closed
    PROPERTY A5 prop_a5_rows_without_ledgers_hold_no_acquisition ANCHOR check_closed
    PROPERTY A6 prop_a6_acquisition_keys_are_unique ANCHOR check_closed *)

Record Lock := {
  body : nat;
  basic_block : nat;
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

(** The frame stores the fields in this order. *)
Definition fields (row : Lock) : list nat :=
  [body row; basic_block row; mode row; primitive row; resource_kind row; resource row;
   call_start row; call_end row; resource_start row; resource_end row;
   guard_start row; guard_end row].

Definition of_fields (stored : list nat) : option Lock :=
  match stored with
  | [a; b; c; d; e; f; g; h; i; j; k; l] => Some (Build_Lock a b c d e f g h i j k l)
  | _ => None
  end.

(** A0: reading back a written acquisition returns the acquisition. *)
Theorem reading_a_written_acquisition_returns_it : forall row,
  of_fields (fields row) = Some row.
Proof. intros []. reflexivity. Qed.

(** A non-empty range of the source, or the pair 0, 0. *)
Definition optional_range (source_bytes first last : nat) : bool :=
  ((first =? 0) && (last =? 0)) || ((first <? last) && (last <=? source_bytes)).

Definition mode_fits (row : Lock) : bool :=
  ((primitive row =? 1) && (mode row =? 1))
  || ((primitive row =? 2) && ((mode row =? 1) || (mode row =? 2))).

Definition resource_fits (source_bytes : nat) (row : Lock) : bool :=
  (((resource_kind row =? 1) || (resource_kind row =? 2))
     && negb (resource row =? 0)
     && optional_range source_bytes (resource_start row) (resource_end row))
  || ((resource_kind row =? 3)
     && (resource row =? 0) && (resource_start row =? 0) && (resource_end row =? 0)).

Definition valid (bodies source_bytes : nat) (row : Lock) : bool :=
  (body row <? bodies)
  && mode_fits row
  && resource_fits source_bytes row
  && (call_start row <? call_end row)
  && (call_end row <=? source_bytes)
  && optional_range source_bytes (guard_start row) (guard_end row).

Definition is_optional_range (source_bytes first last : nat) : Prop :=
  (first = 0 /\ last = 0) \/ (first < last <= source_bytes).

Lemma optional_range_spec : forall source_bytes first last,
  optional_range source_bytes first last = true <-> is_optional_range source_bytes first last.
Proof.
  intros source_bytes first last. unfold optional_range, is_optional_range.
  rewrite orb_true_iff, !andb_true_iff, !Nat.eqb_eq, Nat.ltb_lt, Nat.leb_le. tauto.
Qed.

(** A1: an acquisition is accepted exactly when it names a body of the
    file; its mode is one its primitive has; its lock is either a static
    or a field with a non-zero name and an optional declaration range, or
    untraced with no name and no range; its call is a non-empty range of
    the source; and its guard range is optional. *)
Theorem an_acquisition_is_accepted_exactly_when_it_is_valid : forall bodies source_bytes row,
  valid bodies source_bytes row = true <->
  body row < bodies /\
  ((primitive row = 1 /\ mode row = 1) \/ (primitive row = 2 /\ (mode row = 1 \/ mode row = 2))) /\
  (((resource_kind row = 1 \/ resource_kind row = 2) /\ resource row <> 0 /\
      is_optional_range source_bytes (resource_start row) (resource_end row))
   \/ (resource_kind row = 3 /\ resource row = 0 /\
      resource_start row = 0 /\ resource_end row = 0)) /\
  call_start row < call_end row <= source_bytes /\
  is_optional_range source_bytes (guard_start row) (guard_end row).
Proof.
  intros bodies source_bytes row. unfold valid, mode_fits, resource_fits.
  rewrite !andb_true_iff, !orb_true_iff, !andb_true_iff, !orb_true_iff, negb_true_iff,
    !optional_range_spec, !Nat.ltb_lt, !Nat.leb_le, !Nat.eqb_eq, Nat.eqb_neq.
  tauto.
Qed.

(** A2: an accepted acquisition of a mutex is exclusive. *)
Theorem a_mutex_is_never_acquired_shared : forall bodies source_bytes row,
  valid bodies source_bytes row = true ->
  primitive row = 1 -> mode row = 1.
Proof.
  intros bodies source_bytes row accepted mutex.
  apply an_acquisition_is_accepted_exactly_when_it_is_valid in accepted.
  destruct accepted as (_ & [[_ exclusive] | [other _]] & _); [exact exclusive | lia].
Qed.

(** A3: an accepted acquisition names a definition exactly when its lock
    is traced, and only a traced lock carries a declaration range. *)
Theorem a_lock_is_named_exactly_when_it_is_traced : forall bodies source_bytes row,
  valid bodies source_bytes row = true ->
  (resource row <> 0 <-> resource_kind row <> 3) /\
  (resource_start row < resource_end row -> resource_kind row <> 3).
Proof.
  intros bodies source_bytes row accepted.
  apply an_acquisition_is_accepted_exactly_when_it_is_valid in accepted.
  destruct accepted as (_ & _ & [(kind & named & _) | (untraced & unnamed & first & last)] & _).
  - repeat split; intros; [lia | exact named | lia].
  - repeat split; intros; lia.
Qed.

Record Ledger := { visited : nat; emitted : nat; excluded : nat }.

Definition rows_of (target : nat) (bodies_of_rows : list nat) : nat :=
  length (filter (fun row => row =? target) bodies_of_rows).

Definition closes (target : nat) (lock_bodies : list nat) (ledger : Ledger) : bool :=
  (visited ledger =? emitted ledger + excluded ledger)
  && (emitted ledger =? rows_of target lock_bodies).

(** A4: a closing ledger accounts for every candidate call the producer
    visited in its body: each was emitted as a row or counted as
    excluded. *)
Theorem a_closing_ledger_counts_every_acquisition : forall target lock_bodies ledger,
  closes target lock_bodies ledger = true ->
  visited ledger = rows_of target lock_bodies + excluded ledger.
Proof.
  intros target lock_bodies ledger is_closed. unfold closes in is_closed.
  rewrite andb_true_iff, !Nat.eqb_eq in is_closed. lia.
Qed.

Theorem a_ledger_that_misses_a_row_does_not_close : forall target lock_bodies ledger,
  emitted ledger < rows_of target lock_bodies ->
  closes target lock_bodies ledger = false.
Proof.
  intros target lock_bodies ledger fewer. unfold closes.
  replace (emitted ledger =? rows_of target lock_bodies) with false
    by (symmetry; apply Nat.eqb_neq; lia).
  apply andb_false_r.
Qed.

(** A file either reports locks, with one ledger for each of its bodies,
    or does not, with no ledger. [ledgers] is the number of ledgers and
    [closing] says that each of them closes. *)
Definition family_accepted (bodies ledgers rows : nat) (closing : bool) : bool :=
  match ledgers with
  | 0 => rows =? 0
  | _ => (ledgers =? bodies) && closing
  end.

(** A5: rows accepted without any ledger hold no acquisition, so a file
    that does not report locks cannot assert one. *)
Theorem rows_without_ledgers_hold_no_acquisition : forall bodies rows closing,
  family_accepted bodies 0 rows closing = true -> rows = 0.
Proof.
  intros bodies rows closing accepted. simpl in accepted.
  apply Nat.eqb_eq in accepted. exact accepted.
Qed.

(** With at least one ledger, there is one for each body. *)
Theorem a_reporting_file_has_a_ledger_for_each_body : forall bodies ledgers rows closing,
  0 < ledgers ->
  family_accepted bodies ledgers rows closing = true -> ledgers = bodies /\ closing = true.
Proof.
  intros bodies ledgers rows closing some accepted.
  destruct ledgers as [| fewer]; [lia |]. simpl in accepted.
  rewrite andb_true_iff in accepted. destruct accepted as [same closed].
  split; [apply Nat.eqb_eq; exact same | exact closed].
Qed.

(** Rows are stored ordered by key. A repeated key shows as two equal
    neighbours. *)
Fixpoint no_equal_neighbours (keys : list (nat * nat)) : bool :=
  match keys with
  | first :: (second :: _) as rest =>
      negb ((fst first =? fst second) && (snd first =? snd second))
      && no_equal_neighbours rest
  | _ => true
  end.

(** A6: in a list with no equal neighbours, no key equals the next. *)
Theorem acquisition_keys_are_unique : forall keys,
  no_equal_neighbours keys = true ->
  forall before after first second,
  keys = before ++ first :: second :: after ->
  first <> second.
Proof.
  intros keys. induction keys as [| head rest hypothesis]; intros checked before after first second shape.
  - destruct before; discriminate.
  - destruct before as [| skipped before].
    + simpl in shape. injection shape as same_head same_rest. subst head rest.
      simpl in checked. rewrite andb_true_iff, negb_true_iff, andb_false_iff, !Nat.eqb_neq in checked.
      intro equal. subst second. destruct checked as [[differs | differs] _]; apply differs; reflexivity.
    + simpl in shape. injection shape as same_head same_rest. subst head.
      apply (hypothesis) with (before := before) (after := after); [| exact same_rest].
      destruct rest as [| next others]; [destruct before; discriminate |].
      simpl in checked. rewrite andb_true_iff in checked. tauto.
Qed.

Theorem a_repeated_key_is_refused : forall key rest,
  no_equal_neighbours (key :: key :: rest) = false.
Proof.
  intros [first second] rest. simpl. rewrite !Nat.eqb_refl. reflexivity.
Qed.

Print Assumptions reading_a_written_acquisition_returns_it.
Print Assumptions an_acquisition_is_accepted_exactly_when_it_is_valid.
Print Assumptions a_mutex_is_never_acquired_shared.
Print Assumptions a_lock_is_named_exactly_when_it_is_traced.
Print Assumptions a_closing_ledger_counts_every_acquisition.
Print Assumptions a_ledger_that_misses_a_row_does_not_close.
Print Assumptions rows_without_ledgers_hold_no_acquisition.
Print Assumptions a_reporting_file_has_a_ledger_for_each_body.
Print Assumptions acquisition_keys_are_unique.
Print Assumptions a_repeated_key_is_refused.
