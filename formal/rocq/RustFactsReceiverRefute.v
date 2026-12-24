From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The syntactic ownership check records a method call as a move of its
    receiver, and reports later uses of the receiver as uses after move.
    The compiler records how it took each receiver. A use-after-move
    finding is set aside when the compiler borrowed the receiver of the
    call the finding names as the move, and that receiver is the place the
    finding is about.

    A finding is modelled by what the rule reads of it: whether it is a
    use-after-move finding, how the compiler took the receiver of the call
    it names (if it recorded that), and whether that receiver is a use of
    the finding's place.

    PROPERTY X0 prop_x0_nothing_is_added_and_order_is_kept ANCHOR split_moves
    PROPERTY X1 prop_x1_a_finding_is_set_aside_only_for_a_borrowed_receiver_that_is_the_place ANCHOR borrowed_receiver_refutes
    PROPERTY X2 prop_x2_a_missing_fact_or_a_receiver_taken_by_value_never_refutes ANCHOR borrowed_receiver_refutes
    PROPERTY X3 prop_x3_a_finding_of_another_kind_always_remains ANCHOR split_moves
    PROPERTY X4 prop_x4_splitting_what_remains_sets_nothing_more_aside ANCHOR split_by_borrowed_receivers *)

Inductive access := Copy | Move | SharedBorrow | MutBorrow | TwoPhaseMutBorrow.

Definition is_borrow (taken : access) : bool :=
  match taken with
  | SharedBorrow | MutBorrow | TwoPhaseMutBorrow => true
  | Copy | Move => false
  end.

Record finding := {
  is_use_after_move : bool;
  receiver : option access;
  receiver_is_the_place : bool;
}.

Definition refutes (receiver_taken : option access) (is_the_place : bool) : bool :=
  is_the_place &&
  match receiver_taken with
  | Some taken => is_borrow taken
  | None => false
  end.

Definition set_aside (found : finding) : bool :=
  is_use_after_move found && refutes (receiver found) (receiver_is_the_place found).

Definition refuted (findings : list finding) : list finding := filter set_aside findings.
Definition kept (findings : list finding) : list finding :=
  filter (fun found => negb (set_aside found)) findings.

(** X0: the two lists hold exactly the input findings, each once, and each
    list is the input restricted to its findings, so order is kept. *)
Theorem nothing_is_added_and_order_is_kept : forall findings,
  length (refuted findings) + length (kept findings) = length findings /\
  (forall found, In found findings <-> In found (refuted findings) \/ In found (kept findings)) /\
  (forall found, ~ (In found (refuted findings) /\ In found (kept findings))).
Proof.
  intro findings. unfold refuted, kept. split; [| split].
  - induction findings as [| found rest hypothesis]; simpl; [reflexivity |].
    destruct (set_aside found); simpl; lia.
  - intro found. rewrite !filter_In, negb_true_iff.
    destruct (set_aside found); tauto.
  - intros found [aside remains].
    apply filter_In in aside. apply filter_In in remains.
    destruct aside as [_ aside]. destruct remains as [_ remains].
    rewrite aside in remains. discriminate.
Qed.

(** X1: a finding is set aside only when it is a use-after-move finding,
    the compiler recorded how it took the receiver, it borrowed it, and
    the receiver is the finding's place. *)
Theorem a_finding_is_set_aside_only_for_a_borrowed_receiver_that_is_the_place :
  forall findings found, In found (refuted findings) ->
  is_use_after_move found = true /\
  receiver_is_the_place found = true /\
  exists taken, receiver found = Some taken /\ is_borrow taken = true.
Proof.
  intros findings found member. unfold refuted in member.
  apply filter_In in member. destruct member as [_ aside].
  unfold set_aside, refutes in aside.
  apply andb_true_iff in aside. destruct aside as [moved aside].
  apply andb_true_iff in aside. destruct aside as [place taken].
  split; [exact moved | split; [exact place |]].
  destruct (receiver found) as [access |]; [| discriminate].
  exists access. split; [reflexivity | exact taken].
Qed.

(** X2: when the compiler recorded nothing for the receiver, or took it by
    value or by copy, or the receiver is not the place, nothing is refuted. *)
Theorem a_missing_fact_or_a_receiver_taken_by_value_never_refutes :
  forall is_the_place,
  refutes None is_the_place = false /\
  refutes (Some Move) is_the_place = false /\
  refutes (Some Copy) is_the_place = false /\
  (forall receiver_taken, refutes receiver_taken false = false).
Proof.
  intro is_the_place. unfold refutes. simpl.
  rewrite !andb_false_r. split; [reflexivity | split; [reflexivity | split; [reflexivity |]]].
  intro receiver_taken. reflexivity.
Qed.

(** X3: a finding of another kind remains, whatever the facts say. *)
Theorem a_finding_of_another_kind_always_remains : forall findings found,
  In found findings -> is_use_after_move found = false -> In found (kept findings).
Proof.
  intros findings found member other. unfold kept.
  apply filter_In. split; [exact member |].
  unfold set_aside. rewrite other. reflexivity.
Qed.

(** X4: splitting the remaining findings again sets nothing aside, and
    without any recorded receiver every finding remains. *)
Theorem splitting_what_remains_sets_nothing_more_aside : forall findings,
  refuted (kept findings) = [] /\
  kept (kept findings) = kept findings /\
  ((forall found, In found findings -> receiver found = None) -> kept findings = findings).
Proof.
  intro findings. unfold refuted, kept. split; [| split].
  - induction findings as [| found rest hypothesis]; simpl; [reflexivity |].
    destruct (set_aside found) eqn:aside; simpl; [exact hypothesis |].
    rewrite aside. exact hypothesis.
  - induction findings as [| found rest hypothesis]; simpl; [reflexivity |].
    destruct (set_aside found) eqn:aside; simpl; [exact hypothesis |].
    rewrite aside. simpl. rewrite hypothesis. reflexivity.
  - induction findings as [| found rest hypothesis]; intro absent; simpl; [reflexivity |].
    assert (set_aside found = false) as remains.
    { unfold set_aside, refutes. rewrite (absent found (or_introl eq_refl)).
      rewrite andb_false_r. apply andb_false_r. }
    rewrite remains. simpl. rewrite hypothesis; [reflexivity |].
    intros other member. apply absent. right. exact member.
Qed.

Print Assumptions nothing_is_added_and_order_is_kept.
Print Assumptions a_finding_is_set_aside_only_for_a_borrowed_receiver_that_is_the_place.
Print Assumptions a_missing_fact_or_a_receiver_taken_by_value_never_refutes.
Print Assumptions a_finding_of_another_kind_always_remains.
Print Assumptions splitting_what_remains_sets_nothing_more_aside.
