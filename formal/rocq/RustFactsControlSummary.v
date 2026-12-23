From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Sorting.Permutation Lia.
Import ListNotations.

(** The control profile records, for each basic block of a compiled function
    body, how the block ends (its terminator). libcpg condenses the
    terminators of one body into a summary: how many can unwind into cleanup
    code in the same body, how many let an unwind leave the body, and how
    many are calls of each class. This model states what the summary means.

    Numeric codes are the wire contract: unwind action 1 is Continue (an
    unwind leaves the body), 5 is Cleanup (an unwind enters a cleanup block of
    the same body); terminator kind 3 is UnwindResume; call class 1 is a
    declared function, 2 an indirect call, 3 an unknown operand.

    PROPERTY K0 prop_k0_summary_counts_are_exact ANCHOR summarize_terminators
    PROPERTY K1 prop_k1_no_unwind_claim_is_sound ANCHOR summarize_terminators
    PROPERTY K2 prop_k2_any_unwinding_terminator_is_reported ANCHOR summarize_terminators
    PROPERTY K3 prop_k3_call_classes_partition_the_terminators ANCHOR summarize_terminators
    PROPERTY K4 prop_k4_summary_ignores_terminator_order ANCHOR summarize_terminators
    PROPERTY K5 prop_k5_unmatched_function_has_no_summary ANCHOR control_summary *)

Record Terminator := {
  kind : nat;
  unwind_action : nat;
  call_class : nat
}.

Definition enters_cleanup (terminator : Terminator) : bool :=
  unwind_action terminator =? 5.

Definition unwind_leaves_body (terminator : Terminator) : bool :=
  (unwind_action terminator =? 1) || (kind terminator =? 3).

Definition has_class (class : nat) (terminator : Terminator) : bool :=
  call_class terminator =? class.

Fixpoint tally (test : Terminator -> bool) (terminators : list Terminator) : nat :=
  match terminators with
  | [] => 0
  | head :: rest => (if test head then 1 else 0) + tally test rest
  end.

Record Summary := {
  cleanup_unwinds : nat;
  escaping_unwinds : nat;
  declared_calls : nat;
  indirect_calls : nat;
  unknown_calls : nat;
  not_calls : nat
}.

Definition summarize (terminators : list Terminator) : Summary :=
  {| cleanup_unwinds := tally enters_cleanup terminators;
     escaping_unwinds := tally unwind_leaves_body terminators;
     declared_calls := tally (has_class 1) terminators;
     indirect_calls := tally (has_class 2) terminators;
     unknown_calls := tally (has_class 3) terminators;
     not_calls := tally (has_class 0) terminators |}.

Definition may_unwind (summary : Summary) : bool :=
  0 <? cleanup_unwinds summary + escaping_unwinds summary.

(** K0: each count is exactly the number of terminators with the property. *)
Theorem tally_counts_exactly : forall test terminators,
  tally test terminators = length (filter test terminators).
Proof.
  intros test terminators. induction terminators as [| head rest hypothesis];
    simpl; [reflexivity |].
  destruct (test head); simpl; rewrite hypothesis; reflexivity.
Qed.

Lemma tally_zero_means_none : forall test terminators,
  tally test terminators = 0 ->
  forall terminator, In terminator terminators -> test terminator = false.
Proof.
  intros test terminators. induction terminators as [| head rest hypothesis];
    simpl; intros zero terminator member; [contradiction |].
  destruct (test head) eqn:head_test; [discriminate |].
  destruct member as [is_head | in_rest].
  - subst. exact head_test.
  - apply hypothesis; assumption.
Qed.

Lemma tally_positive_if_some : forall test terminators terminator,
  In terminator terminators -> test terminator = true ->
  0 < tally test terminators.
Proof.
  intros test terminators terminator. induction terminators as [| head rest hypothesis];
    simpl; intros member holds; [contradiction |].
  destruct member as [is_head | in_rest].
  - subst. rewrite holds. lia.
  - specialize (hypothesis in_rest holds). lia.
Qed.

(** K1: when the summary says the body cannot unwind, no terminator enters
    cleanup and none lets an unwind leave the body. *)
Theorem no_unwind_claim_is_sound : forall terminators terminator,
  may_unwind (summarize terminators) = false ->
  In terminator terminators ->
  enters_cleanup terminator = false /\ unwind_leaves_body terminator = false.
Proof.
  intros terminators terminator quiet member. unfold may_unwind in quiet.
  simpl in quiet. apply Nat.ltb_ge in quiet.
  split; apply (tally_zero_means_none _ terminators); try assumption; lia.
Qed.

(** K2: any terminator that can unwind makes the summary say so. *)
Theorem any_unwinding_terminator_is_reported : forall terminators terminator,
  In terminator terminators ->
  enters_cleanup terminator = true \/ unwind_leaves_body terminator = true ->
  may_unwind (summarize terminators) = true.
Proof.
  intros terminators terminator member [enters | leaves];
    unfold may_unwind; simpl; apply Nat.ltb_lt.
  - pose proof (tally_positive_if_some enters_cleanup terminators terminator member enters).
    lia.
  - pose proof (tally_positive_if_some unwind_leaves_body terminators terminator member leaves).
    lia.
Qed.

(** K3: with call classes in the wire's range 0 to 3, the four class counts
    add up to the number of terminators. *)
Theorem call_classes_partition_the_terminators : forall terminators,
  (forall terminator, In terminator terminators -> call_class terminator <= 3) ->
  let summary := summarize terminators in
  not_calls summary + declared_calls summary + indirect_calls summary +
    unknown_calls summary = length terminators.
Proof.
  intros terminators. simpl. induction terminators as [| head rest hypothesis];
    intro in_range; simpl; [reflexivity |].
  assert (rest_in_range : forall terminator, In terminator rest ->
            call_class terminator <= 3)
    by (intros terminator member; apply in_range; right; exact member).
  specialize (hypothesis rest_in_range).
  pose proof (in_range head (or_introl eq_refl)) as head_range.
  unfold has_class in *.
  destruct (call_class head) as [| [| [| [| more]]]]; simpl; lia.
Qed.

(** K4: the summary does not depend on the order of the terminators. *)
Lemma tally_ignores_order : forall test first second,
  Permutation first second -> tally test first = tally test second.
Proof.
  intros test first second same.
  induction same as [| head first_rest second_rest _ hypothesis
                     | left right rest
                     | first middle last _ first_step _ second_step];
    simpl; try lia.
Qed.

Theorem summary_ignores_terminator_order : forall first second,
  Permutation first second -> summarize first = summarize second.
Proof.
  intros first second same. unfold summarize.
  rewrite (tally_ignores_order enters_cleanup first second same),
    (tally_ignores_order unwind_leaves_body first second same),
    (tally_ignores_order (has_class 1) first second same),
    (tally_ignores_order (has_class 2) first second same),
    (tally_ignores_order (has_class 3) first second same),
    (tally_ignores_order (has_class 0) first second same).
  reflexivity.
Qed.

(** K5: a function has a summary only when a compiler body was matched to
    it; an unmatched function has none, never a default "cannot unwind". *)
Definition summary_for (matched : option (list Terminator)) : option Summary :=
  option_map summarize matched.

Theorem unmatched_function_has_no_summary : summary_for None = None.
Proof. reflexivity. Qed.

Print Assumptions tally_counts_exactly.
Print Assumptions tally_zero_means_none.
Print Assumptions tally_positive_if_some.
Print Assumptions no_unwind_claim_is_sound.
Print Assumptions any_unwinding_terminator_is_reported.
Print Assumptions call_classes_partition_the_terminators.
Print Assumptions tally_ignores_order.
Print Assumptions summary_ignores_terminator_order.
Print Assumptions unmatched_function_has_no_summary.
