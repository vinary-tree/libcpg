From Stdlib Require Import Bool.Bool Arith.PeanoNat Lia.

(** Pure admission decision. This does not axiomatize systemd or rustc:
    observations enter as explicit inputs, and every accepted observation
    must satisfy each independent gate. The reserve bounds are arbitrary. *)

Record Input := {
  available_memory : nat;
  minimum_memory : nat;
  available_root : nat;
  minimum_root : nat;
  available_temp : nat;
  minimum_temp : nat;
  compiler_ok : bool;
  source_ok : bool;
  service_ok : bool;
  capture_ok : bool;
  overflowed : bool;
  cancelled : bool;
  children_gone : bool;
  evidence_ok : bool
}.

Definition reserves_ok (i : Input) : bool :=
  (minimum_memory i <=? available_memory i) &&
  (minimum_root i <=? available_root i) &&
  (minimum_temp i <=? available_temp i).

Definition admit (i : Input) : bool :=
  reserves_ok i && compiler_ok i && source_ok i &&
  service_ok i && capture_ok i && negb (overflowed i) &&
  negb (cancelled i) && children_gone i && evidence_ok i.

Theorem reserves_sound : forall i,
  reserves_ok i = true ->
  minimum_memory i <= available_memory i /\
  minimum_root i <= available_root i /\
  minimum_temp i <= available_temp i.
Proof.
  intros i H.
  unfold reserves_ok in H.
  repeat rewrite andb_true_iff in H.
  destruct H as [[Hm Hr] Ht].
  repeat split; apply Nat.leb_le; assumption.
Qed.

Theorem admit_sound : forall i,
  admit i = true ->
  minimum_memory i <= available_memory i /\
  minimum_root i <= available_root i /\
  minimum_temp i <= available_temp i /\
  compiler_ok i = true /\ source_ok i = true /\
  service_ok i = true /\ capture_ok i = true /\
  overflowed i = false /\ cancelled i = false /\
  children_gone i = true /\ evidence_ok i = true.
Proof.
  intros i H.
  unfold admit in H.
  repeat rewrite andb_true_iff in H.
  destruct H as [[[[[[[[Hr Hc] Hs] Hservice] Hcapture] Hoverflow]
                    Hcancel] Hchildren] Hevidence].
  apply reserves_sound in Hr as [Hm [Hroot Htemp]].
  apply negb_true_iff in Hoverflow.
  apply negb_true_iff in Hcancel.
  repeat split; assumption.
Qed.

Theorem admit_complete : forall i,
  minimum_memory i <= available_memory i ->
  minimum_root i <= available_root i ->
  minimum_temp i <= available_temp i ->
  compiler_ok i = true -> source_ok i = true ->
  service_ok i = true -> capture_ok i = true ->
  overflowed i = false -> cancelled i = false ->
  children_gone i = true -> evidence_ok i = true ->
  admit i = true.
Proof.
  intros i Hm Hr Ht Hc Hs Hservice Hcapture Hoverflow Hcancel Hchildren Hevidence.
  unfold admit, reserves_ok.
  apply Nat.leb_le in Hm.
  apply Nat.leb_le in Hr.
  apply Nat.leb_le in Ht.
  rewrite Hm, Hr, Ht, Hc, Hs, Hservice, Hcapture,
          Hoverflow, Hcancel, Hchildren, Hevidence.
  reflexivity.
Qed.

Theorem admit_rejects_missing_gate : forall i,
  minimum_memory i > available_memory i \/
  minimum_root i > available_root i \/
  minimum_temp i > available_temp i \/
  compiler_ok i = false \/ source_ok i = false \/
  service_ok i = false \/ capture_ok i = false \/
  overflowed i = true \/ cancelled i = true \/
  children_gone i = false \/ evidence_ok i = false ->
  admit i = false.
Proof.
  intros i Hmissing.
  destruct (admit i) eqn:Hadmit; [|reflexivity].
  apply admit_sound in Hadmit.
  destruct Hadmit as [Hm [Hr [Ht [Hc [Hs [Hservice [Hcapture
                       [Hoverflow [Hcancel [Hchildren Hevidence]]]]]]]]]].
  repeat match goal with
    | H : _ \/ _ |- _ => destruct H
    end; try lia; congruence.
Qed.
