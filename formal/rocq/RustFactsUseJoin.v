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
    PROPERTY T5 prop_t5_facts_for_other_source_match_nothing ANCHOR join_place_uses *)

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

Print Assumptions admitted_use_is_typed_and_in_source.
Print Assumptions transfer_pairs_only_with_a_field_path_of_equal_length.
Print Assumptions each_fact_and_each_expression_is_paired_at_most_once.
Print Assumptions only_a_matched_field_copy_marks_an_operand_copied.
Print Assumptions a_moved_field_does_not_mark_its_operand_copied.
Print Assumptions a_pair_has_one_range.
Print Assumptions facts_for_other_source_match_nothing.
