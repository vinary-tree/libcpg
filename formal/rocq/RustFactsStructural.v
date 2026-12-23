From Stdlib Require Import Bool.Bool Arith.PeanoNat.

(** The structural gate is a pure post-compilation decision. Rustc's MIR
    enumeration is an empirical refinement obligation, not an axiom here.
    A Complete wire candidate may contain no SITE rows at T3a3. *)

Record Observation := {
  body_count : nat;
  visited_bodies : nat;
  ledger_count : nat;
  eligible_sites : nat;
  full_compilation_success : bool;
  identity_checked : bool;
  within_caps : bool
}.

Definition complete_candidate (o : Observation) : bool :=
  full_compilation_success o && identity_checked o && within_caps o &&
  Nat.eqb (visited_bodies o) (body_count o) &&
  Nat.eqb (ledger_count o) (body_count o) &&
  Nat.eqb (eligible_sites o) 0.

Theorem complete_candidate_sound : forall o,
  complete_candidate o = true ->
  full_compilation_success o = true /\ identity_checked o = true /\
  within_caps o = true /\ visited_bodies o = body_count o /\
  ledger_count o = body_count o /\ eligible_sites o = 0.
Proof.
  intros o H.
  unfold complete_candidate in H.
  repeat rewrite andb_true_iff in H.
  repeat rewrite Nat.eqb_eq in H.
  tauto.
Qed.

Theorem complete_candidate_complete : forall o,
  full_compilation_success o = true -> identity_checked o = true ->
  within_caps o = true -> visited_bodies o = body_count o ->
  ledger_count o = body_count o -> eligible_sites o = 0 ->
  complete_candidate o = true.
Proof.
  intros o Hsuccess Hidentity Hcaps Hvisited Hledgers Heligible.
  unfold complete_candidate.
  rewrite Hsuccess, Hidentity, Hcaps, Hvisited, Hledgers, Heligible.
  simpl. repeat rewrite Nat.eqb_refl. reflexivity.
Qed.

Theorem eligible_site_forbids_empty_complete : forall o,
  eligible_sites o <> 0 -> complete_candidate o = false.
Proof.
  intros o Heligible.
  destruct (complete_candidate o) eqn:Hcandidate; [|reflexivity].
  apply complete_candidate_sound in Hcandidate.
  tauto.
Qed.

Theorem failed_compiler_forbids_complete : forall o,
  full_compilation_success o = false -> complete_candidate o = false.
Proof.
  intros o Hfailed.
  unfold complete_candidate. rewrite Hfailed. reflexivity.
Qed.
