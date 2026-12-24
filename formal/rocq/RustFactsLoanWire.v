From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Loan rows record each borrow the borrow checker saw and the byte
    extent over which it is live; stored rows record each variable a suspension
    keeps. They travel as three more frame kinds of a minor-1 place-use
    file. This model states when a set of such rows is accepted.

    Loan kinds: 1 shared, 2 mutable, 3 two-phase mutable, 4 unique (the
    exclusive borrow a closure takes).

    PROPERTY B0 prop_b0_decoding_returns_exactly_the_encoded_rows ANCHOR frames
    PROPERTY B1 prop_b1_a_loan_is_accepted_exactly_when_it_is_valid ANCHOR validate_loan
    PROPERTY B2 prop_b2_code_outside_the_live_extent_is_outside_the_borrow ANCHOR is_over_in
    PROPERTY B3 prop_b3_only_a_two_phase_loan_is_activated ANCHOR validate_loan
    PROPERTY B4 prop_b4_a_stored_variable_is_accepted_exactly_when_it_is_valid ANCHOR validate_stored
    PROPERTY B5 prop_b5_one_ledger_counts_loans_and_stored_variables_together ANCHOR check_closed
    PROPERTY B6 prop_b6_loan_keys_and_stored_keys_are_unique ANCHOR check_closed *)

Record Loan := {
  body : nat;
  loan : nat;
  kind : nat;
  live_at_suspension : bool;
  live_at_return : bool;
  activated : bool;
  start_byte : nat;
  end_byte : nat;
  live_start : nat;
  live_end : nat
}.

(** The frame stores the numeric fields in this order; the three flags
    share one byte. *)
Definition fields (row : Loan) : list nat * (bool * bool * bool) :=
  ([body row; loan row; kind row; start_byte row; end_byte row; live_start row; live_end row],
   (live_at_suspension row, live_at_return row, activated row)).

Definition of_fields (stored : list nat * (bool * bool * bool)) : option Loan :=
  match stored with
  | ([a; b; c; d; e; f; g], (x, y, z)) => Some (Build_Loan a b c x y z d e f g)
  | _ => None
  end.

(** B0: reading back a written loan returns the loan. *)
Theorem reading_a_written_loan_returns_it : forall row,
  of_fields (fields row) = Some row.
Proof. intros []. reflexivity. Qed.

Definition in_source (source_bytes first last : nat) : bool :=
  (first <? last) && (last <=? source_bytes).

Definition known_kind (row : Loan) : bool := (1 <=? kind row) && (kind row <=? 4).

Definition valid (bodies source_bytes : nat) (row : Loan) : bool :=
  (body row <? bodies)
  && known_kind row
  && ((kind row =? 3) || negb (activated row))
  && in_source source_bytes (start_byte row) (end_byte row)
  && (live_start row <=? start_byte row)
  && (end_byte row <=? live_end row)
  && (live_end row <=? source_bytes).

(** B1: a loan is accepted exactly when it names a body of the file, has a
    registered kind, is activated only if it is two-phase, borrows a
    non-empty range of the source, and has a live extent inside the source
    that contains that range. *)
Theorem a_loan_is_accepted_exactly_when_it_is_valid : forall bodies source_bytes row,
  valid bodies source_bytes row = true <->
  body row < bodies /\ 1 <= kind row <= 4 /\
  (activated row = true -> kind row = 3) /\
  start_byte row < end_byte row /\ live_start row <= start_byte row /\
  end_byte row <= live_end row /\ live_end row <= source_bytes.
Proof.
  intros bodies source_bytes row. unfold valid, known_kind, in_source.
  rewrite !andb_true_iff, orb_true_iff, negb_true_iff, !Nat.ltb_lt, !Nat.leb_le, Nat.eqb_eq.
  destruct (activated row); intuition (try lia; try discriminate).
Qed.

(** A range lies outside the live extent when it ends at or before the
    extent starts, or starts at or after the extent ends. *)
Definition is_over_in (row : Loan) (first last : nat) : bool :=
  (last <=? live_start row) || (live_end row <=? first).

(** B2: the live extent contains the borrow expression, so a non-empty
    range outside the extent shares no byte with the borrow expression. *)
Theorem code_outside_the_live_extent_is_outside_the_borrow :
  forall bodies source_bytes row first last,
  valid bodies source_bytes row = true ->
  first < last ->
  is_over_in row first last = true ->
  last <= start_byte row \/ end_byte row <= first.
Proof.
  intros bodies source_bytes row first last accepted non_empty outside.
  apply a_loan_is_accepted_exactly_when_it_is_valid in accepted.
  unfold is_over_in in outside. rewrite orb_true_iff, !Nat.leb_le in outside. lia.
Qed.

(** The borrow expression itself is never outside its own live extent. *)
Theorem a_borrow_is_inside_its_own_live_extent : forall bodies source_bytes row,
  valid bodies source_bytes row = true ->
  is_over_in row (start_byte row) (end_byte row) = false.
Proof.
  intros bodies source_bytes row accepted.
  apply a_loan_is_accepted_exactly_when_it_is_valid in accepted.
  unfold is_over_in. rewrite orb_false_iff, !Nat.leb_gt. lia.
Qed.

(** B3: only a two-phase loan carries the activated flag. *)
Theorem only_a_two_phase_loan_is_activated : forall bodies source_bytes row,
  valid bodies source_bytes row = true ->
  activated row = true -> kind row = 3.
Proof.
  intros bodies source_bytes row accepted.
  apply a_loan_is_accepted_exactly_when_it_is_valid in accepted. tauto.
Qed.

Record Stored := {
  stored_body : nat;
  suspension_start : nat;
  suspension_end : nat;
  declaration_start : nat;
  declaration_end : nat
}.

Definition stored_valid (bodies source_bytes : nat) (row : Stored) : bool :=
  (stored_body row <? bodies)
  && in_source source_bytes (suspension_start row) (suspension_end row)
  && in_source source_bytes (declaration_start row) (declaration_end row).

(** B4: a stored variable is accepted exactly when it names a body and
    both its suspension and its binding are non-empty ranges of the
    source. *)
Theorem a_stored_variable_is_accepted_exactly_when_it_is_valid :
  forall bodies source_bytes row,
  stored_valid bodies source_bytes row = true <->
  stored_body row < bodies /\
  suspension_start row < suspension_end row <= source_bytes /\
  declaration_start row < declaration_end row <= source_bytes.
Proof.
  intros bodies source_bytes row. unfold stored_valid, in_source.
  rewrite !andb_true_iff, !Nat.ltb_lt, !Nat.leb_le. tauto.
Qed.

Record Ledger := { visited : nat; emitted : nat; excluded : nat }.

Definition rows_of (target : nat) (bodies_of_rows : list nat) : nat :=
  length (filter (fun row => row =? target) bodies_of_rows).

(** One ledger per body counts its loans and its stored variables
    together. *)
Definition closes (target : nat) (loan_bodies stored_bodies : list nat) (ledger : Ledger) : bool :=
  (visited ledger =? emitted ledger + excluded ledger)
  && (emitted ledger =? rows_of target loan_bodies + rows_of target stored_bodies).

(** B5: a closing ledger accounts for every loan and every stored variable
    the producer visited in its body: each was emitted or counted as
    excluded. *)
Theorem one_ledger_counts_loans_and_stored_variables_together :
  forall target loan_bodies stored_bodies ledger,
  closes target loan_bodies stored_bodies ledger = true ->
  visited ledger =
    rows_of target loan_bodies + rows_of target stored_bodies + excluded ledger.
Proof.
  intros target loan_bodies stored_bodies ledger is_closed. unfold closes in is_closed.
  rewrite andb_true_iff, !Nat.eqb_eq in is_closed. lia.
Qed.

Theorem a_ledger_that_ignores_stored_variables_does_not_close :
  forall target loan_bodies stored_bodies ledger,
  0 < rows_of target stored_bodies ->
  emitted ledger = rows_of target loan_bodies ->
  closes target loan_bodies stored_bodies ledger = false.
Proof.
  intros target loan_bodies stored_bodies ledger some only_loans.
  unfold closes. rewrite only_loans.
  replace (rows_of target loan_bodies =? rows_of target loan_bodies + rows_of target stored_bodies)
    with false by (symmetry; apply Nat.eqb_neq; lia).
  apply andb_false_r.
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

Definition ordered (keys : list (nat * nat)) : Prop :=
  forall before after first second,
  keys = before ++ first :: second :: after ->
  fst first < fst second \/ (fst first = fst second /\ snd first <= snd second).

(** B6: in an ordered list with no equal neighbours, every row's key is
    strictly below the next one's, so no key occurs twice in a row. *)
Theorem loan_keys_and_stored_keys_are_unique : forall keys,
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

Print Assumptions reading_a_written_loan_returns_it.
Print Assumptions a_loan_is_accepted_exactly_when_it_is_valid.
Print Assumptions code_outside_the_live_extent_is_outside_the_borrow.
Print Assumptions a_borrow_is_inside_its_own_live_extent.
Print Assumptions only_a_two_phase_loan_is_activated.
Print Assumptions a_stored_variable_is_accepted_exactly_when_it_is_valid.
Print Assumptions one_ledger_counts_loans_and_stored_variables_together.
Print Assumptions a_ledger_that_ignores_stored_variables_does_not_close.
Print Assumptions loan_keys_and_stored_keys_are_unique.
Print Assumptions a_repeated_key_is_refused.
