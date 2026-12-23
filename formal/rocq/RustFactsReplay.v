From Stdlib Require Import Bool.Bool.

(** This pure replay gate is distinct from the initial-publication gate:
    an existing byte-identical final name can be visible without a
    successful directory sync. The executable refinement test injects both
    fsync outcomes at the actual no-replace collision branch. *)

Record ReplayObservation := {
  exact_bytes : bool;
  directory_synced : bool
}.

Definition replay_complete (o : ReplayObservation) : bool :=
  exact_bytes o && directory_synced o.

Theorem replay_complete_sound : forall o,
  replay_complete o = true ->
  exact_bytes o = true /\ directory_synced o = true.
Proof.
  intros [Hbytes Hsync] H.
  unfold replay_complete in H; simpl in H.
  destruct Hbytes, Hsync; simpl in H; try discriminate;
    split; reflexivity.
Qed.

Theorem replay_failed_sync_cannot_complete : forall o,
  directory_synced o = false -> replay_complete o = false.
Proof.
  intros [Hbytes Hsync] H; unfold replay_complete; simpl in *.
  rewrite H. apply andb_false_r.
Qed.

Theorem replay_exact_synced_is_complete : forall o,
  exact_bytes o = true -> directory_synced o = true ->
  replay_complete o = true.
Proof.
  intros [Hbytes Hsync] Hbytes' Hsync'.
  unfold replay_complete; simpl in *.
  rewrite Hbytes', Hsync'. reflexivity.
Qed.
