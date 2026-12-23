(* Source-order invariance of semantic import evidence.
   Candidate identities and scores are stable source facts. Program-local
   node/file indices are deliberately absent: a permutation changes them,
   so executable tests must compare normalized source identities. *)
From Stdlib Require Import Lists.List Sorting.Permutation Arith.PeanoNat.
Import ListNotations.

Definition Candidate := (nat * nat)%type.

Definition best (candidates : list Candidate) (candidate : Candidate) : Prop :=
  In candidate candidates /\
  forall other, In other candidates -> snd other <= snd candidate.

Theorem best_is_permutation_invariant :
  forall before after candidate,
    Permutation before after ->
    (best before candidate <-> best after candidate).
Proof.
  intros before after candidate Hperm.
  unfold best.
  split; intros [Hmember Hmax]; split.
  - eapply Permutation_in; eauto.
  - intros other Hafter.
    apply Hmax.
    eapply Permutation_in; [apply Permutation_sym; exact Hperm | exact Hafter].
  - eapply Permutation_in; [apply Permutation_sym; exact Hperm | exact Hmember].
  - intros other Hbefore.
    apply Hmax.
    eapply Permutation_in; eauto.
Qed.

Definition unique_best (candidates : list Candidate) : Prop :=
  exists candidate, best candidates candidate /\
    forall other, best candidates other -> other = candidate.

Theorem exact_resolution_is_permutation_invariant :
  forall before after,
    Permutation before after ->
    (unique_best before <-> unique_best after).
Proof.
  intros before after Hperm.
  unfold unique_best.
  split; intros [candidate [Hbest Hunique]]; exists candidate; split.
  - apply (proj1 (best_is_permutation_invariant _ _ _ Hperm)); exact Hbest.
  - intros other Hother; apply Hunique.
    apply (proj2 (best_is_permutation_invariant _ _ _ Hperm)); exact Hother.
  - apply (proj2 (best_is_permutation_invariant _ _ _ Hperm)); exact Hbest.
  - intros other Hother; apply Hunique.
    apply (proj1 (best_is_permutation_invariant _ _ _ Hperm)); exact Hother.
Qed.

Definition ambiguous_best (candidates : list Candidate) : Prop :=
  exists left right, left <> right /\
    best candidates left /\ best candidates right.

Theorem ambiguous_resolution_is_permutation_invariant :
  forall before after,
    Permutation before after ->
    (ambiguous_best before <-> ambiguous_best after).
Proof.
  intros before after Hperm.
  unfold ambiguous_best.
  split.
  - intros [left [right [Hdistinct [Hleft Hright]]]].
    exists left, right; split; [exact Hdistinct | split].
    + apply (proj1 (best_is_permutation_invariant _ _ _ Hperm)); exact Hleft.
    + apply (proj1 (best_is_permutation_invariant _ _ _ Hperm)); exact Hright.
  - intros [left [right [Hdistinct [Hleft Hright]]]].
    exists left, right; split; [exact Hdistinct | split].
    + apply (proj2 (best_is_permutation_invariant _ _ _ Hperm)); exact Hleft.
    + apply (proj2 (best_is_permutation_invariant _ _ _ Hperm)); exact Hright.
Qed.

(* A semantic edge is indexed by stable source identity, not global NodeId.
   Membership is the set observation of the sorted/deduplicated overlay. *)
Definition emitted (edge : nat) (sources : list (list nat)) : Prop :=
  exists local, In local sources /\ In edge local.

Theorem overlay_membership_is_permutation_invariant :
  forall before after edge,
    Permutation before after ->
    (emitted edge before <-> emitted edge after).
Proof.
  intros before after edge Hperm.
  unfold emitted.
  split; intros [local [Hsource Hedge]]; exists local; split; auto.
  - eapply Permutation_in; eauto.
  - eapply Permutation_in; [apply Permutation_sym; exact Hperm | exact Hsource].
Qed.
