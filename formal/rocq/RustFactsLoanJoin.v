From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia Sorting.Permutation.
Import ListNotations.

(** libcpg admits loan facts, attaches them to graph nodes by the byte
    range of the borrow expression, and uses them to set aside
    conflicting-borrow findings. This model states when a fact is
    admitted, when a finding is refuted and what that implies, and that
    nothing is lost in either split.

    Kinds: 1 shared, 2 mutable, 3 two-phase mutable, 4 unique.

    PROPERTY H0 prop_h0_a_loan_is_admitted_exactly_when_the_wire_accepts_it ANCHOR admit_loan
    PROPERTY H1 prop_h1_a_finding_is_refuted_exactly_when_every_loan_of_the_earlier_borrow_is_over ANCHOR ended_loans_refute
    PROPERTY H2 prop_h2_no_loan_fact_refutes_nothing ANCHOR ended_loans_refute
    PROPERTY H3 prop_h3_a_refuted_later_borrow_shares_no_byte_with_any_live_extent ANCHOR ended_loans_refute
    PROPERTY H4 prop_h4_every_finding_is_refuted_or_kept_and_only_conflicts_are_refuted ANCHOR split_conflicts
    PROPERTY H5 prop_h5_every_fact_is_attached_or_compiler_only ANCHOR place_stored
    PROPERTY H6 prop_h6_borrows_of_different_fields_overlap_in_neither_direction ANCHOR different_fields_refute *)

Record Row := {
  body : nat;
  kind : nat;
  flags_known : bool;
  activated : bool;
  start_byte : nat;
  end_byte : nat;
  live_start : nat;
  live_end : nat
}.

(** The wire rule (`RustFactsLoanWire.v`, B1). *)
Definition wire_valid (bodies source_bytes : nat) (row : Row) : Prop :=
  body row < bodies /\ 1 <= kind row <= 4 /\ flags_known row = true /\
  (activated row = true -> kind row = 3) /\
  start_byte row < end_byte row /\ end_byte row <= source_bytes /\
  live_start row <= start_byte row /\ end_byte row <= live_end row /\
  live_end row <= source_bytes.

Definition in_source (source_bytes first last : nat) : bool :=
  (first <? last) && (last <=? source_bytes).

(** Admission as libcpg computes it: the kind is looked up first, then the
    flags, then each range, then the containment of the borrow in the
    extent. *)
Definition admitted_fact (bodies source_bytes : nat) (row : Row) : option Row :=
  if negb ((1 <=? kind row) && (kind row <=? 4)) then None
  else if negb (flags_known row) || (activated row && negb (kind row =? 3)) then None
  else if negb (in_source source_bytes (start_byte row) (end_byte row)) then None
  else if negb (in_source source_bytes (live_start row) (live_end row)) then None
  else if (body row <? bodies) && (live_start row <=? start_byte row)
          && (end_byte row <=? live_end row)
       then Some row else None.

(** H0: a loan is admitted exactly when the wire accepts it, and it is
    admitted unchanged. *)
Theorem a_loan_is_admitted_exactly_when_the_wire_accepts_it :
  forall bodies source_bytes row,
  (admitted_fact bodies source_bytes row = Some row <-> wire_valid bodies source_bytes row) /\
  (forall fact, admitted_fact bodies source_bytes row = Some fact -> fact = row).
Proof.
  intros bodies source_bytes row. unfold admitted_fact, wire_valid, in_source.
  destruct ((1 <=? kind row) && (kind row <=? 4)) eqn:registered; simpl.
  2: { rewrite andb_false_iff, !Nat.leb_gt in registered.
       split; [split; [discriminate | intro valid; lia] | discriminate]. }
  rewrite andb_true_iff, !Nat.leb_le in registered.
  destruct (flags_known row) eqn:known; simpl.
  2: { split; [split; [discriminate | intros [_ [_ [absurd _]]]; discriminate] | discriminate]. }
  destruct (activated row) eqn:active; simpl.
  - destruct (kind row =? 3) eqn:two_phase; simpl.
    2: { apply Nat.eqb_neq in two_phase.
         split; [split; [discriminate | intros [_ [_ [_ [only _]]]]; specialize (only eq_refl); lia]
                | discriminate]. }
    apply Nat.eqb_eq in two_phase.
    destruct ((start_byte row <? end_byte row) && (end_byte row <=? source_bytes)) eqn:borrow; simpl.
    2: { rewrite andb_false_iff, Nat.ltb_ge, Nat.leb_gt in borrow.
         split; [split; [discriminate | intro valid; lia] | discriminate]. }
    rewrite andb_true_iff, Nat.ltb_lt, Nat.leb_le in borrow.
    destruct ((live_start row <? live_end row) && (live_end row <=? source_bytes)) eqn:extent; simpl.
    2: { rewrite andb_false_iff, Nat.ltb_ge, Nat.leb_gt in extent.
         split; [split; [discriminate | intro valid; lia] | discriminate]. }
    rewrite andb_true_iff, Nat.ltb_lt, Nat.leb_le in extent.
    destruct ((body row <? bodies) && (live_start row <=? start_byte row)
              && (end_byte row <=? live_end row)) eqn:contained.
    + rewrite !andb_true_iff, Nat.ltb_lt, !Nat.leb_le in contained.
      split; [split; [intros _; repeat split; try lia; intros _; exact two_phase | reflexivity]
             | intros fact same; injection same as same; symmetry; exact same].
    + rewrite !andb_false_iff, Nat.ltb_ge, !Nat.leb_gt in contained.
      split; [split; [discriminate | intro valid; lia] | discriminate].
  - destruct ((start_byte row <? end_byte row) && (end_byte row <=? source_bytes)) eqn:borrow; simpl.
    2: { rewrite andb_false_iff, Nat.ltb_ge, Nat.leb_gt in borrow.
         split; [split; [discriminate | intro valid; lia] | discriminate]. }
    rewrite andb_true_iff, Nat.ltb_lt, Nat.leb_le in borrow.
    destruct ((live_start row <? live_end row) && (live_end row <=? source_bytes)) eqn:extent; simpl.
    2: { rewrite andb_false_iff, Nat.ltb_ge, Nat.leb_gt in extent.
         split; [split; [discriminate | intro valid; lia] | discriminate]. }
    rewrite andb_true_iff, Nat.ltb_lt, Nat.leb_le in extent.
    destruct ((body row <? bodies) && (live_start row <=? start_byte row)
              && (end_byte row <=? live_end row)) eqn:contained.
    + rewrite !andb_true_iff, Nat.ltb_lt, !Nat.leb_le in contained.
      split; [split; [intros _; repeat split; try lia; discriminate | reflexivity]
             | intros fact same; injection same as same; symmetry; exact same].
    + rewrite !andb_false_iff, Nat.ltb_ge, !Nat.leb_gt in contained.
      split; [split; [discriminate | intro valid; lia] | discriminate].
Qed.

(** A loan is over in a range that lies wholly outside its live extent. *)
Definition is_over_in (row : Row) (first last : nat) : bool :=
  (last <=? live_start row) || (live_end row <=? first).

(** The loans of an earlier borrow refute a conflict with a later borrow
    at [first, last) when there is at least one and every one is over
    there. *)
Definition ended_loans_refute (earlier : list Row) (first last : nat) : bool :=
  negb (match earlier with [] => true | _ => false end)
  && forallb (fun row => is_over_in row first last) earlier.

(** H1: the rule, stated as a proposition. *)
Theorem a_finding_is_refuted_exactly_when_every_loan_of_the_earlier_borrow_is_over :
  forall earlier first last,
  ended_loans_refute earlier first last = true <->
  earlier <> [] /\ forall row, In row earlier -> is_over_in row first last = true.
Proof.
  intros earlier first last. unfold ended_loans_refute.
  rewrite andb_true_iff, forallb_forall, negb_true_iff.
  destruct earlier as [| head rest]; split.
  - intros [absurd _]. discriminate.
  - intros [absurd _]. contradiction.
  - intros [_ every]. split; [discriminate | exact every].
  - intros [_ every]. split; [reflexivity | exact every].
Qed.

(** H2: with no loan fact for the earlier borrow, nothing is refuted. *)
Theorem no_loan_fact_refutes_nothing : forall first last,
  ended_loans_refute [] first last = false.
Proof. reflexivity. Qed.

(** H3: when a finding is refuted, no byte of the later borrow lies in the
    live extent of any loan of the earlier borrow. *)
Theorem a_refuted_later_borrow_shares_no_byte_with_any_live_extent :
  forall earlier first last,
  ended_loans_refute earlier first last = true ->
  forall row, In row earlier ->
  forall byte, first <= byte < last -> ~ (live_start row <= byte < live_end row).
Proof.
  intros earlier first last refuted row member byte inside.
  apply a_finding_is_refuted_exactly_when_every_loan_of_the_earlier_borrow_is_over in refuted.
  destruct refuted as [_ every]. specialize (every row member).
  unfold is_over_in in every. rewrite orb_true_iff, !Nat.leb_le in every. lia.
Qed.

(** Filtering a list by a test and by its negation loses and repeats
    nothing. *)
Lemma the_two_sides_of_a_filter_hold_every_element :
  forall (Item : Type) (test : Item -> bool) (items : list Item),
  Permutation (filter test items ++ filter (fun item => negb (test item)) items) items.
Proof.
  intros Item test items. induction items as [| head rest hypothesis]; simpl.
  - constructor.
  - destruct (test head); simpl.
    + constructor. exact hypothesis.
    + apply Permutation_sym. apply Permutation_cons_app. apply Permutation_sym.
      exact hypothesis.
Qed.

Section Split.

(** A finding: whether it is a conflicting-borrow finding, the loans of
    its earlier borrow, and the range of its later borrow. *)
Variable Finding : Type.
Variable is_conflict : Finding -> bool.
Variable earlier_loans : Finding -> list Row.
Variable later_range : Finding -> nat * nat.

Definition refuted (finding : Finding) : bool :=
  is_conflict finding
  && ended_loans_refute (earlier_loans finding)
       (fst (later_range finding)) (snd (later_range finding)).

Definition split (findings : list Finding) : list Finding * list Finding :=
  partition refuted findings.

(** H4: every finding is refuted or kept, never both and never lost; each
    side keeps the original order; and only conflicting-borrow findings
    whose earlier loans are all over are refuted. *)
Theorem every_finding_is_refuted_or_kept_and_only_conflicts_are_refuted :
  forall findings,
  fst (split findings) = filter refuted findings /\
  snd (split findings) = filter (fun finding => negb (refuted finding)) findings /\
  Permutation (fst (split findings) ++ snd (split findings)) findings /\
  (forall finding, In finding (fst (split findings)) ->
     is_conflict finding = true /\
     ended_loans_refute (earlier_loans finding)
       (fst (later_range finding)) (snd (later_range finding)) = true) /\
  (forall finding, In finding (snd (split findings)) -> refuted finding = false).
Proof.
  intro findings. unfold split.
  assert (sides : partition refuted findings =
      (filter refuted findings, filter (fun finding => negb (refuted finding)) findings))
    by apply partition_as_filter.
  rewrite sides. simpl. repeat split.
  - apply the_two_sides_of_a_filter_hold_every_element.
  - apply filter_In in H. destruct H as [_ holds]. unfold refuted in holds.
    apply andb_true_iff in holds. tauto.
  - apply filter_In in H. destruct H as [_ holds]. unfold refuted in holds.
    apply andb_true_iff in holds. tauto.
  - intros finding member. apply filter_In in member. destruct member as [_ holds].
    apply negb_true_iff in holds. exact holds.
Qed.

End Split.

(** Where a fact goes: attached ([inl]) when everything it must be joined
    to was found, otherwise compiler-only ([inr]). A loan needs its borrow
    expression; a stored variable needs its suspension and its binding. *)
Definition place (found : bool) (fact : nat) : nat + nat :=
  if found then inl fact else inr fact.

Definition attached (found : nat -> bool) (facts : list nat) : list nat :=
  filter found facts.
Definition compiler_only (found : nat -> bool) (facts : list nat) : list nat :=
  filter (fun fact => negb (found fact)) facts.

(** H5: every fact is attached or compiler-only, never both, and a fact is
    attached exactly when everything it is joined to was found. *)
Theorem every_fact_is_attached_or_compiler_only : forall found facts fact,
  In fact facts ->
  (In fact (attached found facts) <-> place (found fact) fact = inl fact) /\
  (In fact (compiler_only found facts) <-> place (found fact) fact = inr fact) /\
  (In fact (attached found facts) <-> ~ In fact (compiler_only found facts)).
Proof.
  intros found facts fact member. unfold attached, compiler_only, place.
  rewrite !filter_In. destruct (found fact) eqn:answer; simpl.
  - split; [| split].
    + split; [reflexivity | intros _; split; [exact member | reflexivity]].
    + split; [intros [_ absurd]; discriminate | discriminate].
    + split; [intros _ [_ absurd]; discriminate | intros _; split; [exact member | reflexivity]].
  - split; [| split].
    + split; [intros [_ absurd]; discriminate | discriminate].
    + split; [reflexivity | intros _; split; [exact member | reflexivity]].
    + split; [intros [_ absurd]; discriminate
             | intro none; exfalso; apply none; split; [exact member | reflexivity]].
Qed.

(** A stored variable is found only when both its suspension and its
    binding are. *)
Theorem a_stored_variable_needs_its_suspension_and_its_binding :
  forall suspension binding fact,
  place (suspension && binding) fact = inl fact <-> suspension = true /\ binding = true.
Proof.
  intros [] [] fact; unfold place; simpl; split; intro holds;
    try discriminate; try tauto; destruct holds; discriminate.
Qed.

(** A step of a place path: a field, or anything else (a dereference, an
    index, a variant). *)
Inductive Step := Field (index : nat) | Other (code : nat).

Definition step_eqb (first second : Step) : bool :=
  match first, second with
  | Field a, Field b => a =? b
  | Other a, Other b => a =? b
  | _, _ => false
  end.

Lemma step_eqb_eq : forall first second, step_eqb first second = true <-> first = second.
Proof.
  intros [a | a] [b | b]; simpl; try (split; discriminate).
  - rewrite Nat.eqb_eq. split; [intro same; subst; reflexivity | intro same; injection same; tauto].
  - rewrite Nat.eqb_eq. split; [intro same; subst; reflexivity | intro same; injection same; tauto].
Qed.

Definition both_fields (first second : Step) : bool :=
  match first, second with Field _, Field _ => true | _, _ => false end.

(** Two paths name different fields when, at the first step where they
    differ, both steps are fields. *)
Fixpoint different_fields (first second : list Step) : bool :=
  match first, second with
  | a :: first_rest, b :: second_rest =>
      if step_eqb a b then different_fields first_rest second_rest else both_fields a b
  | _, _ => false
  end.

(** H6: borrows of different fields of one variable do not overlap:
    neither place contains the other, and the rule does not depend on the
    order of the two borrows. *)
Theorem borrows_of_different_fields_overlap_in_neither_direction :
  forall first second,
  different_fields first second = true ->
  ~ (exists rest, second = first ++ rest) /\
  ~ (exists rest, first = second ++ rest) /\
  different_fields second first = true.
Proof.
  intro first. induction first as [| a first_rest hypothesis]; intros second differ.
  - simpl in differ. discriminate.
  - destruct second as [| b second_rest]; simpl in differ; [discriminate |].
    destruct (step_eqb a b) eqn:same.
    + apply step_eqb_eq in same. subst b.
      destruct (hypothesis second_rest differ) as [forward [backward symmetric]].
      split; [| split].
      * intros [rest holds]. simpl in holds. injection holds as holds.
        apply forward. exists rest. exact holds.
      * intros [rest holds]. simpl in holds. injection holds as holds.
        apply backward. exists rest. exact holds.
      * simpl. rewrite (proj2 (step_eqb_eq a a) eq_refl). exact symmetric.
    + assert (distinct : a <> b).
      { intro equal. apply step_eqb_eq in equal. rewrite equal in same. discriminate. }
      split; [| split].
      * intros [rest holds]. simpl in holds. injection holds as head _.
        apply distinct. symmetry. exact head.
      * intros [rest holds]. simpl in holds. injection holds as head _.
        apply distinct. exact head.
      * simpl. destruct (step_eqb b a) eqn:reverse.
        -- apply step_eqb_eq in reverse. exfalso. apply distinct. symmetry. exact reverse.
        -- destruct a, b; simpl in differ |- *; first [exact differ | discriminate].
Qed.

Print Assumptions a_loan_is_admitted_exactly_when_the_wire_accepts_it.
Print Assumptions borrows_of_different_fields_overlap_in_neither_direction.
Print Assumptions a_finding_is_refuted_exactly_when_every_loan_of_the_earlier_borrow_is_over.
Print Assumptions no_loan_fact_refutes_nothing.
Print Assumptions a_refuted_later_borrow_shares_no_byte_with_any_live_extent.
Print Assumptions every_finding_is_refuted_or_kept_and_only_conflicts_are_refuted.
Print Assumptions every_fact_is_attached_or_compiler_only.
Print Assumptions a_stored_variable_needs_its_suspension_and_its_binding.
