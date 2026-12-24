From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Sorting.Permutation Lia.
Import ListNotations.

(** Place-use rows record a use of a place through a path (`pair.left`) or a
    borrow of a place (`&x`). They travel as extra frames of a minor-1 file.
    This model states when a set of rows is accepted.

    A path step is a field index below [field_limit], an enum variant
    encoded from [field_limit] up to [downcast_limit], or one of the codes
    [subslice], [constant_index], [index] and [deref]; the eight path slots
    of the byte layout are padded with [unused].

    PROPERTY W0 prop_w0_decoding_returns_exactly_the_encoded_rows ANCHOR decode
    PROPERTY W1 prop_w1_a_row_is_accepted_exactly_when_it_is_valid ANCHOR validate_row
    PROPERTY W2 prop_w2_two_rows_with_one_key_are_refused ANCHOR check_closed
    PROPERTY W3 prop_w3_a_ledger_that_does_not_close_is_refused ANCHOR check_closed
    PROPERTY W4 prop_w4_row_order_does_not_change_the_bytes ANCHOR encode
    PROPERTY W5 prop_w5_a_file_without_use_frames_is_not_a_use_file ANCHOR decode *)

Definition field_limit : nat := 2147483648.
Definition downcast_limit : nat := 3221225472.
Definition subslice : nat := 4294967291.
Definition constant_index : nat := 4294967292.
Definition index : nat := 4294967293.
Definition deref : nat := 4294967294.
Definition unused : nat := 4294967295.
Definition max_path : nat := 8.

Record Row := {
  body : nat;
  block : nat;
  statement : nat;
  operand : nat;
  start_byte : nat;
  end_byte : nat;
  access : nat;
  path : list nat
}.

Definition is_step (step : nat) : bool :=
  (step <? downcast_limit) || (step =? subslice) || (step =? constant_index)
  || (step =? index) || (step =? deref).

Definition is_transfer (code : nat) : bool := (code =? 1) || (code =? 2).

(** W1: the per-row rule, for a file with [bodies] bodies and a source of
    [source_bytes] bytes. *)
Definition valid_row (bodies source_bytes : nat) (row : Row) : bool :=
  (body row <? bodies)
  && (operand row =? 0)
  && (start_byte row <? end_byte row)
  && (end_byte row <=? source_bytes)
  && (1 <=? access row) && (access row <=? 5)
  && (length (path row) <=? max_path)
  && negb (is_transfer (access row) && (length (path row) =? 0))
  && forallb is_step (path row).

Theorem valid_row_means_the_rule : forall bodies source_bytes row,
  valid_row bodies source_bytes row = true <->
  body row < bodies /\ operand row = 0 /\
  start_byte row < end_byte row <= source_bytes /\
  1 <= access row <= 5 /\ length (path row) <= max_path /\
  (is_transfer (access row) = true -> length (path row) <> 0) /\
  (forall step, In step (path row) -> is_step step = true).
Proof.
  intros bodies source_bytes row. unfold valid_row.
  rewrite !andb_true_iff, negb_true_iff, forallb_forall,
    !Nat.ltb_lt, !Nat.leb_le, Nat.eqb_eq.
  split.
  - intros [[[[[[[[in_body first] ordered] bounded] low] high] short] has_path] steps].
    repeat split; try assumption.
    intros transfer empty. rewrite transfer in has_path. simpl in has_path.
    apply Nat.eqb_neq in has_path. contradiction.
  - intros [in_body [first [[ordered bounded] [[low high] [short [has_path steps]]]]]].
    repeat split; try assumption.
    destruct (is_transfer (access row)) eqn:transfer; simpl; [| reflexivity].
    apply Nat.eqb_neq. apply has_path. reflexivity.
Qed.

(** The byte layout pads the path to eight slots; reading takes the first
    [length] slots back. *)
Definition pad (steps : list nat) : list nat :=
  steps ++ repeat unused (max_path - length steps).

Definition unpad (count : nat) (slots : list nat) : list nat := firstn count slots.

(** W0: reading back a written path returns the path. *)
Theorem unpad_of_pad_is_the_path : forall steps,
  unpad (length steps) (pad steps) = steps.
Proof.
  intro steps. unfold unpad, pad.
  rewrite firstn_app, firstn_all, Nat.sub_diag. simpl. apply app_nil_r.
Qed.

Lemma pad_fills_eight_slots : forall steps,
  length steps <= max_path -> length (pad steps) = max_path.
Proof.
  intros steps short. unfold pad. rewrite length_app, repeat_length. lia.
Qed.

(** The key no two rows of a file may share. *)
Definition key (row : Row) : nat * nat * nat * nat :=
  (body row, block row, statement row, operand row).

Record Ledger := {
  ledger_body : nat;
  visited : nat;
  emitted : nat;
  excluded : nat
}.

Definition rows_of (target : nat) (rows : list Row) : nat :=
  length (filter (fun row => body row =? target) rows).

Definition closes (rows : list Row) (ledger : Ledger) : Prop :=
  visited ledger = emitted ledger + excluded ledger /\
  emitted ledger = rows_of (ledger_body ledger) rows.

(** A file is accepted when every row is valid, keys are distinct, there is
    exactly one ledger per body, and every ledger closes. *)
Definition accepted (bodies source_bytes : nat) (rows : list Row)
    (ledgers : list Ledger) : Prop :=
  (forall row, In row rows -> valid_row bodies source_bytes row = true) /\
  NoDup (map key rows) /\
  map ledger_body ledgers = seq 0 bodies /\
  (forall ledger, In ledger ledgers -> closes rows ledger).

(** W2: an accepted file has no two rows with one key. *)
Theorem accepted_rows_have_distinct_keys : forall bodies source_bytes rows ledgers,
  accepted bodies source_bytes rows ledgers -> NoDup (map key rows).
Proof.
  intros bodies source_bytes rows ledgers [_ [distinct _]]. exact distinct.
Qed.

Theorem repeated_key_is_refused : forall bodies source_bytes before row twin after ledgers,
  key row = key twin ->
  ~ accepted bodies source_bytes (before ++ row :: twin :: after) ledgers.
Proof.
  intros bodies source_bytes before row twin after ledgers same [_ [distinct _]].
  rewrite map_app in distinct. simpl in distinct.
  apply NoDup_remove_2 in distinct. apply distinct.
  apply in_or_app. right. left. symmetry. exact same.
Qed.

(** W3: in an accepted file every ledger closes, and every body has one. *)
Theorem accepted_ledgers_close : forall bodies source_bytes rows ledgers ledger,
  accepted bodies source_bytes rows ledgers ->
  In ledger ledgers ->
  visited ledger = emitted ledger + excluded ledger /\
  emitted ledger = rows_of (ledger_body ledger) rows.
Proof.
  intros bodies source_bytes rows ledgers ledger [_ [_ [_ closed]]] member.
  exact (closed ledger member).
Qed.

Theorem accepted_has_one_ledger_per_body : forall bodies source_bytes rows ledgers,
  accepted bodies source_bytes rows ledgers -> length ledgers = bodies.
Proof.
  intros bodies source_bytes rows ledgers [_ [_ [one_each _]]].
  rewrite <- (length_map ledger_body), one_each. apply length_seq.
Qed.

(** W4: acceptance does not depend on the order of the rows. *)
Lemma rows_of_ignores_order : forall target first second,
  Permutation first second -> rows_of target first = rows_of target second.
Proof.
  intros target first second same. unfold rows_of.
  induction same as [| head first_rest second_rest _ hypothesis
                     | left right rest
                     | first middle last _ first_step _ second_step];
    simpl; try reflexivity.
  - destruct (body head =? target); simpl; rewrite hypothesis; reflexivity.
  - destruct (body left =? target), (body right =? target); reflexivity.
  - rewrite first_step. exact second_step.
Qed.

Theorem acceptance_ignores_row_order :
  forall bodies source_bytes first second ledgers,
  Permutation first second ->
  accepted bodies source_bytes first ledgers ->
  accepted bodies source_bytes second ledgers.
Proof.
  intros bodies source_bytes first second ledgers same
    [valid [distinct [one_each closed]]].
  split; [| split; [| split]].
  - intros row member. apply valid.
    exact (Permutation_in row (Permutation_sym same) member).
  - exact (Permutation_NoDup (Permutation_map key same) distinct).
  - exact one_each.
  - intros ledger member. destruct (closed ledger member) as [balance count].
    split; [exact balance |]. rewrite count.
    apply rows_of_ignores_order. exact same.
Qed.

(** W5: only a minor-1 file with a ledger for every body is a use file; a
    file with no use frames has no ledgers. *)
Definition is_use_file (minor bodies : nat) (ledgers : list Ledger) : Prop :=
  minor = 1 /\ length ledgers = bodies.

Theorem file_without_use_frames_is_not_a_use_file : forall minor bodies,
  bodies <> 0 -> ~ is_use_file minor bodies [].
Proof.
  intros minor bodies nonempty [_ count]. simpl in count. congruence.
Qed.

Theorem minor_zero_file_is_not_a_use_file : forall bodies ledgers,
  ~ is_use_file 0 bodies ledgers.
Proof.
  intros bodies ledgers [minor _]. discriminate.
Qed.

Print Assumptions valid_row_means_the_rule.
Print Assumptions unpad_of_pad_is_the_path.
Print Assumptions pad_fills_eight_slots.
Print Assumptions accepted_rows_have_distinct_keys.
Print Assumptions repeated_key_is_refused.
Print Assumptions accepted_ledgers_close.
Print Assumptions accepted_has_one_ledger_per_body.
Print Assumptions rows_of_ignores_order.
Print Assumptions acceptance_ignores_row_order.
Print Assumptions file_without_use_frames_is_not_a_use_file.
Print Assumptions minor_zero_file_is_not_a_use_file.
