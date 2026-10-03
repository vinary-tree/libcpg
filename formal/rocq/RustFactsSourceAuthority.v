From Stdlib Require Import Bool.Bool.

(** A driver may report Prepared only if it used an owned source snapshot,
    observed the same bytes in rustc's SourceMap, and all independent
    compiler and first-capability gates succeeded. These are admission
    obligations, not axioms about rustc's implementation. *)

Record Observation := {
  owned_loader : bool;
  compiler_identity : bool;
  supported_mode : bool;
  compilation_success : bool;
  compiler_equals_snapshot : bool;
  source_map_equals_snapshot : bool
}.

Definition admit (o : Observation) : bool :=
  owned_loader o && compiler_identity o && supported_mode o &&
  compilation_success o && compiler_equals_snapshot o &&
  source_map_equals_snapshot o.

Theorem admit_sound : forall o,
  admit o = true ->
  owned_loader o = true /\ compiler_identity o = true /\
  supported_mode o = true /\ compilation_success o = true /\
  compiler_equals_snapshot o = true /\
  source_map_equals_snapshot o = true.
Proof.
  intros [a b c d e f] H.
  simpl in *.
  destruct a, b, c, d, e, f; simpl in *; intuition discriminate.
Qed.

Theorem admit_complete : forall o,
  owned_loader o = true -> compiler_identity o = true ->
  supported_mode o = true -> compilation_success o = true ->
  compiler_equals_snapshot o = true ->
  source_map_equals_snapshot o = true -> admit o = true.
Proof.
  intros o Ho Hc Hm Hs Hb Hmap.
  unfold admit.
  rewrite Ho, Hc, Hm, Hs, Hb, Hmap.
  reflexivity.
Qed.

Theorem path_restoration_is_not_authority : forall o,
  owned_loader o = false -> admit o = false.
Proof.
  intros o H.
  unfold admit.
  rewrite H.
  reflexivity.
Qed.

(** An owned read depends on the snapshot, not on the live path at any
    time; this is the A -> B -> A race exclusion in the pure model. *)
Definition owned_read {A : Type} (snapshot _live_path : A) : A := snapshot.

Theorem owned_read_ignores_path_mutations : forall (A : Type)
  (snapshot before during after : A),
  owned_read snapshot before = owned_read snapshot during /\
  owned_read snapshot during = owned_read snapshot after.
Proof.
  intros. split; reflexivity.
Qed.
