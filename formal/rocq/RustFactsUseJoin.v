From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Place-use facts (a use through a field path, or a borrow) are paired
    with the relations the syntactic ownership graph reconstructs. This model
    states when a fact is admitted, when a fact and a relation are paired,
    and what a pairing lets a consumer conclude.

    Access codes: 1 Copy, 2 Move, 3 shared borrow, 4 mutable borrow,
    5 two-phase mutable borrow. Relation kinds: 1 move, 3 shared borrow,
    4 mutable borrow. A key is the byte range of an expression.

    PROPERTY T0 prop_t0_admitted_use_is_typed_and_in_source ANCHOR admit_place_use
    PROPERTY T1 prop_t1_a_transfer_pairs_only_with_a_field_path_of_equal_length ANCHOR transfer_matches_expression
    PROPERTY T2 prop_t2_each_fact_and_each_expression_is_paired_at_most_once ANCHOR join_place_uses
    PROPERTY T3 prop_t3_only_a_matched_field_copy_marks_an_operand_copied ANCHOR copy_at
    PROPERTY T4 prop_t4_shifted_text_is_refused_not_mispaired ANCHOR join_place_uses
    PROPERTY T5 prop_t5_facts_for_other_source_match_nothing ANCHOR join_place_uses
    PROPERTY T6 prop_t6_disjoint_paths_differ_first_at_two_fields ANCHOR paths_are_disjoint
    PROPERTY T7 prop_t7_refutation_needs_one_local_and_disjoint_paths ANCHOR disjoint_field_refutes
    PROPERTY T8 prop_t8_a_receiver_is_followed_by_a_method_name_and_parenthesis ANCHOR is_method_call_on
    PROPERTY T9 prop_t9_a_receiver_mode_comes_from_one_implicit_borrow_at_the_call_start ANCHOR receiver_mode_at *)

(** A decoded row. [steps] holds [true] for a field step and [false] for a
    dereference; [well_formed] says the wire padding and step codes were
    valid. *)
Record Row := {
  row_body : nat;
  row_start : nat;
  row_end : nat;
  row_access : nat;
  row_steps : list bool;
  well_formed : bool
}.

Definition is_transfer (code : nat) : bool := (code =? 1) || (code =? 2).

Definition admits (bodies source_bytes : nat) (row : Row) : bool :=
  well_formed row
  && (1 <=? row_access row) && (row_access row <=? 5)
  && (row_body row <? bodies)
  && (length (row_steps row) <=? 8)
  && (row_start row <? row_end row) && (row_end row <=? source_bytes)
  && negb (is_transfer (row_access row) && (length (row_steps row) =? 0)).

(** T0: an admitted row has a registered access, lies inside the source
    text, and is a transfer only if it has a path. *)
Theorem admitted_use_is_typed_and_in_source : forall bodies source_bytes row,
  admits bodies source_bytes row = true ->
  1 <= row_access row <= 5 /\ row_body row < bodies /\
  row_start row < row_end row <= source_bytes /\
  (is_transfer (row_access row) = true -> row_steps row <> []).
Proof.
  intros bodies source_bytes row admitted. unfold admits in admitted.
  rewrite !andb_true_iff, negb_true_iff, !Nat.leb_le, !Nat.ltb_lt in admitted.
  destruct admitted as [[[[[[[_ low] high] in_body] _] ordered] bounded] has_path].
  repeat split; try assumption.
  intros transfer empty. rewrite transfer, empty in has_path. discriminate.
Qed.

Record Fact := { key : nat; access : nat; steps : list bool }.

(** A relation of the syntactic graph. [segments] is the number of field
    names when the expression text is a local followed only by field names,
    and [None] otherwise. *)
Record Relation := {
  relation_key : nat;
  operand : nat;
  kind : nat;
  segments : option nat
}.

Definition fields_only (path : list bool) : bool := forallb (fun step => step) path.

Definition option_is (value : option nat) (expected : nat) : bool :=
  match value with Some found => found =? expected | None => false end.

Definition agrees (fact : Fact) (relation : Relation) : bool :=
  match kind relation with
  | 1 => is_transfer (access fact) && fields_only (steps fact)
         && option_is (segments relation) (length (steps fact))
  | 3 => access fact =? 3
  | 4 => access fact =? 4
  | _ => false
  end.

Definition unique (target : nat) (keys : list nat) : Prop :=
  count_occ Nat.eq_dec keys target = 1.

Definition paired (facts : list Fact) (relations : list Relation)
    (fact : Fact) (relation : Relation) : Prop :=
  In fact facts /\ In relation relations /\
  key fact = relation_key relation /\
  unique (key fact) (map key facts) /\
  unique (relation_key relation) (map relation_key relations) /\
  agrees fact relation = true.

(** T1: a fact paired with a syntactic move is a Copy or Move through
    fields only, and the expression names exactly that many fields. *)
Theorem transfer_pairs_only_with_a_field_path_of_equal_length :
  forall facts relations fact relation,
  paired facts relations fact relation -> kind relation = 1 ->
  is_transfer (access fact) = true /\ fields_only (steps fact) = true /\
  segments relation = Some (length (steps fact)).
Proof.
  intros facts relations fact relation [_ [_ [_ [_ [_ agreed]]]]] is_move.
  unfold agrees in agreed. rewrite is_move in agreed.
  rewrite !andb_true_iff in agreed. destruct agreed as [[transfer fields] counted].
  repeat split; try assumption.
  unfold option_is in counted. destruct (segments relation) as [found |];
    [| discriminate].
  apply Nat.eqb_eq in counted. subst. reflexivity.
Qed.

(** T2: a fact is paired with relations of one key only, and a relation
    with facts of one key only; each such key occurs once on its side. *)
Theorem each_fact_and_each_expression_is_paired_at_most_once :
  forall facts relations fact other_fact relation other_relation,
  paired facts relations fact relation ->
  (paired facts relations fact other_relation ->
     relation_key other_relation = relation_key relation) /\
  (paired facts relations other_fact relation -> key other_fact = key fact) /\
  unique (key fact) (map key facts) /\
  unique (relation_key relation) (map relation_key relations).
Proof.
  intros facts relations fact other_fact relation other_relation
    [_ [_ [same [fact_once [relation_once _]]]]].
  repeat split; try assumption.
  - intros [_ [_ [other_same _]]]. congruence.
  - intros [_ [_ [other_same _]]]. congruence.
Qed.

(** An operand is marked copied when a paired fact for a relation starting
    at it is a Copy. *)
Definition copied (facts : list Fact) (relations : list Relation) (node : nat) : Prop :=
  exists fact relation,
    paired facts relations fact relation /\ access fact = 1 /\ operand relation = node.

(** T3: only a matched field Copy marks an operand copied. *)
Theorem only_a_matched_field_copy_marks_an_operand_copied :
  forall facts relations node,
  copied facts relations node ->
  exists fact relation,
    paired facts relations fact relation /\ access fact = 1 /\
    operand relation = node /\ kind relation = 1 /\
    fields_only (steps fact) = true /\
    segments relation = Some (length (steps fact)).
Proof.
  intros facts relations node [fact [relation [pair [is_copy at_node]]]].
  exists fact, relation.
  assert (is_move : kind relation = 1).
  { destruct pair as [_ [_ [_ [_ [_ agreed]]]]]. unfold agrees in agreed.
    rewrite is_copy in agreed.
    destruct (kind relation) as [| [| [| [| [| more]]]]];
      simpl in agreed; try discriminate; reflexivity. }
  destruct (transfer_pairs_only_with_a_field_path_of_equal_length
              facts relations fact relation pair is_move) as [_ [fields counted]].
  (* The pairing is given whole; splitting it would unfold its definition. *)
  exact (conj pair (conj is_copy (conj at_node (conj is_move (conj fields counted))))).
Qed.

Theorem a_moved_field_does_not_mark_its_operand_copied :
  forall facts relations node,
  (forall fact relation, paired facts relations fact relation ->
     operand relation = node -> access fact <> 1) ->
  ~ copied facts relations node.
Proof.
  intros facts relations node never [fact [relation [pair [is_copy at_node]]]].
  exact (never fact relation pair at_node is_copy).
Qed.

(** The join runs only when the facts describe the text the graph was built
    from. *)
Definition joined (describes : bool) (facts : list Fact) (relations : list Relation)
    (fact : Fact) (relation : Relation) : Prop :=
  describes = true /\ paired facts relations fact relation.

(** T4: a pair always has one byte range on both sides, so facts for
    shifted text cannot be paired with the wrong expression. *)
Theorem a_pair_has_one_range : forall describes facts relations fact relation,
  joined describes facts relations fact relation ->
  key fact = relation_key relation.
Proof.
  intros describes facts relations fact relation [_ [_ [_ [same _]]]]. exact same.
Qed.

(** T5: facts for other text pair with nothing and mark nothing copied. *)
Theorem facts_for_other_source_match_nothing : forall facts relations fact relation,
  ~ joined false facts relations fact relation.
Proof.
  intros facts relations fact relation [describes _]. discriminate.
Qed.

(** ** Disjoint field paths

    A step is a field (by index) or a dereference. A place is the list of
    steps from a local. Two places overlap when one is a prefix of the
    other: moving [pair] moves [pair.one], and using [pair.one] touches
    part of [pair]. *)
Inductive Step := Field (index : nat) | Deref.

Definition step_eqb (one two : Step) : bool :=
  match one, two with
  | Field a, Field b => a =? b
  | Deref, Deref => true
  | _, _ => false
  end.

Lemma step_eqb_eq : forall one two, step_eqb one two = true <-> one = two.
Proof.
  intros [a |] [b |]; simpl; split; intro same; try discriminate; try reflexivity.
  - apply Nat.eqb_eq in same. subst. reflexivity.
  - injection same as same. subst. apply Nat.eqb_refl.
Qed.

Fixpoint disjoint (first second : list Step) : bool :=
  match first, second with
  | one :: first_rest, two :: second_rest =>
      if step_eqb one two then disjoint first_rest second_rest
      else match one, two with
           | Field _, Field _ => true
           | _, _ => false
           end
  | _, _ => false
  end.

Definition prefix (short long : list Step) : Prop :=
  exists rest, long = short ++ rest.

(** T6: disjoint paths share a prefix and then name two different fields,
    so neither is a prefix of the other, and the relation is symmetric. *)
Theorem disjoint_paths_differ_first_at_two_fields : forall first second,
  disjoint first second = true ->
  exists common a b first_rest second_rest,
    first = common ++ Field a :: first_rest /\
    second = common ++ Field b :: second_rest /\ a <> b.
Proof.
  induction first as [| one first_rest hypothesis]; intros second found;
    [discriminate |].
  destruct second as [| two second_rest]; [discriminate |].
  simpl in found. destruct (step_eqb one two) eqn:same.
  - apply step_eqb_eq in same. subst two.
    destruct (hypothesis second_rest found)
      as [common [a [b [first_tail [second_tail [first_is [second_is differ]]]]]]].
    exists (one :: common), a, b, first_tail, second_tail.
    subst. repeat split; try reflexivity. exact differ.
  - destruct one as [a |]; destruct two as [b |]; try discriminate.
    exists [], a, b, first_rest, second_rest. repeat split; try reflexivity.
    intro equal. subst. simpl in same. rewrite Nat.eqb_refl in same. discriminate.
Qed.

Theorem disjoint_paths_do_not_overlap : forall first second,
  disjoint first second = true -> ~ prefix first second /\ ~ prefix second first.
Proof.
  intros first second found.
  destruct (disjoint_paths_differ_first_at_two_fields first second found)
    as [common [a [b [first_rest [second_rest [first_is [second_is differ]]]]]]].
  subst. split; intros [rest overlap]; rewrite <- app_assoc in overlap;
    apply app_inv_head in overlap; simpl in overlap; injection overlap as same _;
    congruence.
Qed.

Theorem disjoint_is_symmetric : forall first second,
  disjoint first second = disjoint second first.
Proof.
  induction first as [| one first_rest hypothesis]; intros [| two second_rest];
    try reflexivity.
  simpl. destruct (step_eqb one two) eqn:same.
  - apply step_eqb_eq in same. subst.
    replace (step_eqb two two) with true
      by (symmetry; apply step_eqb_eq; reflexivity).
    apply hypothesis.
  - destruct (step_eqb two one) eqn:back.
    + apply step_eqb_eq in back. subst.
      assert (step_eqb one one = true) by (apply step_eqb_eq; reflexivity).
      congruence.
    + destruct one, two; reflexivity.
Qed.

(** A place fact: the body, the compiler local and the path. *)
Record PlaceFact := { place_body : nat; place_local : nat; place_path : list Step }.

Definition refutes (moved used : PlaceFact) : bool :=
  (place_body moved =? place_body used) && (place_local moved =? place_local used)
  && disjoint (place_path moved) (place_path used).

(** T7: a use-after-move finding is set aside only when the move and the
    use start from one local of one body and their places do not overlap. *)
Theorem refutation_needs_one_local_and_disjoint_paths : forall moved used,
  refutes moved used = true ->
  place_body moved = place_body used /\ place_local moved = place_local used /\
  ~ prefix (place_path moved) (place_path used) /\
  ~ prefix (place_path used) (place_path moved).
Proof.
  intros moved used found. unfold refutes in found.
  rewrite !andb_true_iff, !Nat.eqb_eq in found.
  destruct found as [[same_body same_local] apart].
  destruct (disjoint_paths_do_not_overlap _ _ apart) as [forward backward].
  repeat split; assumption.
Qed.

Theorem a_move_is_never_refuted_by_a_use_of_the_same_place : forall fact,
  refutes fact fact = false.
Proof.
  intros [body local path]. unfold refutes. simpl. rewrite !Nat.eqb_refl. simpl.
  induction path as [| step rest hypothesis]; [reflexivity |].
  simpl. replace (step_eqb step step) with true
    by (symmetry; apply step_eqb_eq; reflexivity).
  exact hypothesis.
Qed.

(** ** Receiver mode

    The text after a receiver is classified by three observations: whether
    it starts with a dot, how many identifier bytes follow (and whether the
    first is a digit), and whether an opening parenthesis comes next. *)
Record After := {
  starts_with_dot : bool;
  name_length : nat;
  name_starts_with_digit : bool;
  parenthesis_follows : bool
}.

Definition method_call (rest : After) : bool :=
  starts_with_dot rest && negb (name_length rest =? 0)
  && negb (name_starts_with_digit rest) && parenthesis_follows rest.

(** T8: a receiver is followed by a dot, a method name and a parenthesis;
    a tuple field (`.0`) or a plain field (`.name`) is not a call. *)
Theorem a_receiver_is_followed_by_a_method_name_and_parenthesis : forall rest,
  method_call rest = true ->
  starts_with_dot rest = true /\ 0 < name_length rest /\
  name_starts_with_digit rest = false /\ parenthesis_follows rest = true.
Proof.
  intros rest found. unfold method_call in found.
  rewrite !andb_true_iff, !negb_true_iff, Nat.eqb_neq in found.
  destruct found as [[[dot named] letter] open]. repeat split; try assumption. lia.
Qed.

(** An implicit borrow (start, end, access) and a call (node, start, end).
    A mode is reported for a call when a borrow of access 3 or 5 starts
    where the call starts and ends inside it, and no second borrow claims
    the same call. *)
Definition claims (borrow : nat * nat * nat) (call : nat * nat * nat) : Prop :=
  let '(borrow_start, borrow_end, _) := borrow in
  let '(_, call_start, call_end) := call in
  borrow_start = call_start /\ borrow_end < call_end.

Definition reported (borrows : list (nat * nat * nat)) (call : nat * nat * nat)
    (mode : nat) : Prop :=
  exists borrow, In borrow borrows /\ claims borrow call /\ snd borrow = mode /\
    (mode = 3 \/ mode = 5) /\
    forall other, In other borrows -> claims other call -> other = borrow.

(** T9: a call has at most one reported mode, and it is a borrow mode. *)
Theorem a_receiver_mode_comes_from_one_implicit_borrow_at_the_call_start :
  forall borrows call mode other_mode,
  reported borrows call mode -> reported borrows call other_mode ->
  mode = other_mode /\ (mode = 3 \/ mode = 5).
Proof.
  intros borrows call mode other_mode
    [borrow [present [claimed [is_mode [borrow_mode only]]]]]
    [other [other_present [other_claimed [other_is _]]]].
  rewrite (only other other_present other_claimed) in other_is.
  split; [congruence | exact borrow_mode].
Qed.

Print Assumptions disjoint_paths_differ_first_at_two_fields.
Print Assumptions disjoint_paths_do_not_overlap.
Print Assumptions disjoint_is_symmetric.
Print Assumptions refutation_needs_one_local_and_disjoint_paths.
Print Assumptions a_move_is_never_refuted_by_a_use_of_the_same_place.
Print Assumptions a_receiver_is_followed_by_a_method_name_and_parenthesis.
Print Assumptions a_receiver_mode_comes_from_one_implicit_borrow_at_the_call_start.
Print Assumptions admitted_use_is_typed_and_in_source.
Print Assumptions transfer_pairs_only_with_a_field_path_of_equal_length.
Print Assumptions each_fact_and_each_expression_is_paired_at_most_once.
Print Assumptions only_a_matched_field_copy_marks_an_operand_copied.
Print Assumptions a_moved_field_does_not_mark_its_operand_copied.
Print Assumptions a_pair_has_one_range.
Print Assumptions facts_for_other_source_match_nothing.
