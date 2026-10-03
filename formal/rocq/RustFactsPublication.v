From Stdlib Require Import Bool.Bool.

(** This pure gate precedes a single atomic no-clobber rename. The proof
    concerns the decision over observed booleans; child behavior and actual
    filesystem atomicity remain executable-refinement obligations. *)

Record PublicationObservation := {
  full_compile : bool;
  wire_valid : bool;
  source_equal : bool;
  within_caps : bool;
  child_reaped : bool;
  not_cancelled : bool;
  stage_synced : bool
}.

Definition may_publish (o : PublicationObservation) : bool :=
  full_compile o && wire_valid o && source_equal o && within_caps o &&
  child_reaped o && not_cancelled o && stage_synced o.

Theorem publish_sound : forall o,
  may_publish o = true ->
  full_compile o = true /\ wire_valid o = true /\
  source_equal o = true /\ within_caps o = true /\
  child_reaped o = true /\ not_cancelled o = true /\
  stage_synced o = true.
Proof.
  intros [Hfull Hwire Hsource Hcaps Hreaped Hcancel Hstage] H.
  unfold may_publish in H; simpl in H.
  destruct Hfull, Hwire, Hsource, Hcaps, Hreaped, Hcancel, Hstage;
    simpl in H; try discriminate; repeat split; reflexivity.
Qed.

Theorem publish_complete : forall o,
  full_compile o = true -> wire_valid o = true ->
  source_equal o = true -> within_caps o = true ->
  child_reaped o = true -> not_cancelled o = true ->
  stage_synced o = true -> may_publish o = true.
Proof.
  intros o Hfull Hwire Hsource Hcaps Hreaped Hcancel Hstage.
  unfold may_publish.
  rewrite Hfull, Hwire, Hsource, Hcaps, Hreaped, Hcancel, Hstage.
  reflexivity.
Qed.

Theorem cancelled_or_failed_cannot_publish : forall o,
  full_compile o = false \/ not_cancelled o = false ->
  may_publish o = false.
Proof.
  intros o [Hfailed | Hcancel]; unfold may_publish.
  - rewrite Hfailed. reflexivity.
  - rewrite Hcancel. repeat rewrite andb_false_r. reflexivity.
Qed.
