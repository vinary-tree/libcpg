From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The reconciliation report says, for each fact family, how many facts
    are attached to graph nodes and why each of the others is not. A fact
    that a join left compiler-only is put in one of two lists: no node of
    the graph has its byte range (text the graph does not represent, such
    as the inside of a macro call), or some node has it but the join's
    rule did not accept it.

    A fact is a number below the family's fact count; [has_node fact]
    says some graph node has exactly the fact's byte range.

    PROPERTY M0 prop_m0_every_fact_is_counted_exactly_once ANCHOR reconcile_family
    PROPERTY M1 prop_m1_a_fact_has_no_node_exactly_when_no_node_has_its_range ANCHOR classify_unattached
    PROPERTY M2 prop_m2_the_two_lists_split_the_compiler_only_facts_in_order ANCHOR reconcile_family
    PROPERTY M3 prop_m3_a_family_is_complete_exactly_when_nothing_is_compiler_only ANCHOR is_complete
    PROPERTY M4 prop_m4_the_totals_are_the_sums_over_the_families ANCHOR attached
    PROPERTY M5 prop_m5_a_fact_joined_by_two_ranges_has_a_node_exactly_when_both_do ANCHOR classify_unattached_pair *)

Section Family.

Variable has_node : nat -> bool.

Definition no_node (compiler_only : list nat) : list nat :=
  filter (fun fact => negb (has_node fact)) compiler_only.

Definition not_joinable (compiler_only : list nat) : list nat :=
  filter has_node compiler_only.

Definition attached (facts : nat) (compiler_only : list nat) : nat :=
  facts - length compiler_only.

Lemma the_two_lists_have_every_compiler_only_fact : forall compiler_only,
  length (no_node compiler_only) + length (not_joinable compiler_only)
  = length compiler_only.
Proof.
  intro compiler_only. unfold no_node, not_joinable.
  induction compiler_only as [| fact rest hypothesis]; simpl; [reflexivity |].
  destruct (has_node fact); simpl; lia.
Qed.

(** M0: when the compiler-only facts are among the family's facts, the
    three counts add up to the number of facts. *)
Theorem every_fact_is_counted_exactly_once : forall facts compiler_only,
  length compiler_only <= facts ->
  attached facts compiler_only + length (no_node compiler_only)
    + length (not_joinable compiler_only) = facts.
Proof.
  intros facts compiler_only bounded. unfold attached.
  pose proof (the_two_lists_have_every_compiler_only_fact compiler_only). lia.
Qed.

(** M1: a compiler-only fact is listed as having no node exactly when no
    node has its range, and as not joinable exactly when one does; it is
    never in both lists. *)
Theorem a_fact_has_no_node_exactly_when_no_node_has_its_range :
  forall compiler_only fact, In fact compiler_only ->
  (In fact (no_node compiler_only) <-> has_node fact = false) /\
  (In fact (not_joinable compiler_only) <-> has_node fact = true) /\
  ~ (In fact (no_node compiler_only) /\ In fact (not_joinable compiler_only)).
Proof.
  intros compiler_only fact member. unfold no_node, not_joinable.
  rewrite !filter_In, negb_true_iff. split; [| split].
  - tauto.
  - tauto.
  - intros [[_ none] [_ some]]. rewrite none in some. discriminate.
Qed.

(** M2: each list is the compiler-only list restricted to its facts, so it
    keeps that list's order and holds nothing else. *)
Theorem the_two_lists_split_the_compiler_only_facts_in_order :
  forall compiler_only fact,
  (In fact (no_node compiler_only) -> In fact compiler_only) /\
  (In fact (not_joinable compiler_only) -> In fact compiler_only) /\
  (In fact compiler_only ->
     In fact (no_node compiler_only) \/ In fact (not_joinable compiler_only)).
Proof.
  intros compiler_only fact. unfold no_node, not_joinable.
  rewrite !filter_In, negb_true_iff. split; [tauto | split; [tauto |]].
  intro member. destruct (has_node fact); tauto.
Qed.

(** M3: both lists are empty exactly when the join left nothing
    compiler-only, and then every fact is attached. *)
Theorem a_family_is_complete_exactly_when_nothing_is_compiler_only :
  forall facts compiler_only,
  (no_node compiler_only = [] /\ not_joinable compiler_only = [] <-> compiler_only = []) /\
  (compiler_only = [] -> attached facts compiler_only = facts).
Proof.
  intros facts compiler_only. split.
  - split.
    + intros [none some].
      pose proof (the_two_lists_have_every_compiler_only_fact compiler_only) as total.
      rewrite none, some in total. simpl in total.
      destruct compiler_only; [reflexivity | simpl in total; discriminate].
    + intro empty. subst compiler_only. split; reflexivity.
  - intro empty. subst compiler_only. unfold attached. simpl. lia.
Qed.

End Family.

(** A report: one (facts, attached) pair per family. *)
Definition total_facts (families : list (nat * nat)) : nat :=
  fold_right (fun family total => fst family + total) 0 families.
Definition total_attached (families : list (nat * nat)) : nat :=
  fold_right (fun family total => snd family + total) 0 families.

(** M4: the totals are the sums over the families, adding a family adds
    its counts, and no more facts are attached than exist. *)
Theorem the_totals_are_the_sums_over_the_families : forall families family,
  total_facts (family :: families) = fst family + total_facts families /\
  total_attached (family :: families) = snd family + total_attached families /\
  ((forall each, In each (family :: families) -> snd each <= fst each) ->
   total_attached (family :: families) <= total_facts (family :: families)).
Proof.
  intros families family. split; [reflexivity | split; [reflexivity |]].
  generalize (family :: families). clear family families.
  intro families. induction families as [| head rest hypothesis]; intro bounded.
  - simpl. lia.
  - simpl. pose proof (bounded head (or_introl eq_refl)).
    assert (total_attached rest <= total_facts rest).
    { apply hypothesis. intros each member. apply bounded. right. exact member. }
    lia.
Qed.

(** M5: a fact joined by two ranges (a capture: its closure and the
    binding of the captured variable) has a node exactly when both ranges
    have one, whichever is asked first. *)
Definition pair_has_node (first second : bool) : bool := first && second.

Theorem a_fact_joined_by_two_ranges_has_a_node_exactly_when_both_do :
  forall first second,
  (pair_has_node first second = true <-> first = true /\ second = true) /\
  pair_has_node first second = pair_has_node second first.
Proof.
  intros first second. unfold pair_has_node. split.
  - apply andb_true_iff.
  - apply andb_comm.
Qed.

Print Assumptions every_fact_is_counted_exactly_once.
Print Assumptions a_fact_has_no_node_exactly_when_no_node_has_its_range.
Print Assumptions the_two_lists_split_the_compiler_only_facts_in_order.
Print Assumptions a_family_is_complete_exactly_when_nothing_is_compiler_only.
Print Assumptions the_totals_are_the_sums_over_the_families.
Print Assumptions a_fact_joined_by_two_ranges_has_a_node_exactly_when_both_do.
