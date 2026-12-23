From Stdlib Require Import Bool.Bool Arith.PeanoNat Lists.List Sorting.Permutation.

(** This file specifies the producer's owned admission and classification
    functions. It does not assert that rustc itself is correct or stack-safe.
    Rust integration tests must establish the refinement from Built MIR. *)

Inductive OperandKind := CopyOperand | MoveOperand | OtherOperand.

Record SiteObservation := {
  operand_kind : OperandKind;
  projection_empty : bool;
  direct_local : bool;
  root_span : bool;
  span_bounded : bool
}.

Definition site_supported (o : SiteObservation) : bool :=
  projection_empty o && direct_local o && root_span o && span_bounded o.

Definition site_relation (o : SiteObservation) : option nat :=
  if site_supported o then
    match operand_kind o with
    | CopyOperand => Some 1
    | MoveOperand => Some 2
    | OtherOperand => None
    end
  else None.

(** S1: a produced relation is exactly the compiler Copy or Move kind and
    all four site guards hold. *)
Theorem site_relation_sound : forall o r,
  site_relation o = Some r ->
  site_supported o = true /\
  ((r = 1 /\ operand_kind o = CopyOperand) \/
   (r = 2 /\ operand_kind o = MoveOperand)).
Proof.
  intros o r H.
  unfold site_relation in H.
  destruct (site_supported o) eqn:Hs; [|discriminate].
  destruct (operand_kind o); inversion H; subst; auto.
Qed.

(** S2: every supported Copy and Move site has exactly one relation. *)
Theorem supported_copy_move_complete : forall o,
  site_supported o = true ->
  (operand_kind o = CopyOperand -> site_relation o = Some 1) /\
  (operand_kind o = MoveOperand -> site_relation o = Some 2).
Proof.
  intros o Hs. unfold site_relation. rewrite Hs. split;
    intro Hkind; rewrite Hkind; reflexivity.
Qed.

(** S3: an unsupported guard or non-Copy/Move operand cannot emit. *)
Theorem unsupported_site_excluded : forall o,
  site_supported o = false \/ operand_kind o = OtherOperand ->
  site_relation o = None.
Proof.
  intros o [Hguard | Hkind]; unfold site_relation.
  - rewrite Hguard. reflexivity.
  - destruct (site_supported o); [rewrite Hkind |]; reflexivity.
Qed.

Record TerminalObservation := {
  full_compilation_success : bool;
  identity_checked : bool;
  within_caps : bool;
  source_checked : bool;
  canonical_wire : bool;
  body_count : nat;
  visited_bodies : nat;
  ledger_count : nat;
  eligible_sites : nat;
  emitted_rows : nat
}.

Definition complete_first_site (o : TerminalObservation) : bool :=
  full_compilation_success o && identity_checked o && within_caps o &&
  source_checked o && canonical_wire o &&
  Nat.eqb (visited_bodies o) (body_count o) &&
  Nat.eqb (ledger_count o) (body_count o) &&
  Nat.eqb (emitted_rows o) (eligible_sites o).

(** S4/S5: Complete implies terminal success, independent guards, exhaustive
    bodies/ledgers, and exact row count. The wire codec additionally checks
    duplicate keys, source spans, and per-body ledger equality. *)
Theorem complete_first_site_sound : forall o,
  complete_first_site o = true ->
  full_compilation_success o = true /\ identity_checked o = true /\
  within_caps o = true /\ source_checked o = true /\
  canonical_wire o = true /\ visited_bodies o = body_count o /\
  ledger_count o = body_count o /\ emitted_rows o = eligible_sites o.
Proof.
  intros o H.
  unfold complete_first_site in H.
  repeat rewrite andb_true_iff in H.
  repeat rewrite Nat.eqb_eq in H.
  tauto.
Qed.

Theorem complete_first_site_complete : forall o,
  full_compilation_success o = true -> identity_checked o = true ->
  within_caps o = true -> source_checked o = true ->
  canonical_wire o = true -> visited_bodies o = body_count o ->
  ledger_count o = body_count o -> emitted_rows o = eligible_sites o ->
  complete_first_site o = true.
Proof.
  intros o Hcompile Hidentity Hcaps Hsource Hwire Hvisited Hledger Hrows.
  unfold complete_first_site.
  rewrite Hcompile, Hidentity, Hcaps, Hsource, Hwire.
  rewrite Hvisited, Hledger, Hrows.
  repeat rewrite Nat.eqb_refl. reflexivity.
Qed.

(** S6: a failed compiler cannot authorize any Complete artifact, regardless
    of provisional callback rows or the other gates. *)
Theorem failed_compiler_forbids_complete : forall o,
  full_compilation_success o = false -> complete_first_site o = false.
Proof.
  intros o H. unfold complete_first_site. rewrite H. reflexivity.
Qed.

Theorem lost_or_duplicated_row_forbids_complete : forall o,
  emitted_rows o <> eligible_sites o -> complete_first_site o = false.
Proof.
  intros o Hneq.
  destruct (complete_first_site o) eqn:Hcomplete; [|reflexivity].
  apply complete_first_site_sound in Hcomplete. tauto.
Qed.

(** S7: canonical output is selected from a fixed ordered key domain by
    membership in the observed rows. Callback order is discarded. The wire
    codec refines this abstraction with unique structured SITE keys. *)
Definition admitted_by (visits : list nat) (id : nat) : bool :=
  existsb (Nat.eqb id) visits.

Definition canonical_rows (domain visits : list nat) : list nat :=
  filter (admitted_by visits) domain.

Lemma admitted_by_in : forall visits id,
  admitted_by visits id = true <-> In id visits.
Proof.
  intros visits id. unfold admitted_by. rewrite existsb_exists. split.
  - intros [row [Hin Heq]]. apply Nat.eqb_eq in Heq. subst. exact Hin.
  - intros Hin. exists id. split; [exact Hin | apply Nat.eqb_refl].
Qed.

Theorem canonical_rows_order_independent : forall domain a b,
  Permutation a b -> canonical_rows domain a = canonical_rows domain b.
Proof.
  intros domain a b Hpermutation.
  assert (Hmembership : forall id, admitted_by a id = admitted_by b id).
  { intro id.
    destruct (admitted_by a id) eqn:Ha;
      destruct (admitted_by b id) eqn:Hb; try reflexivity.
    - apply admitted_by_in in Ha.
      apply (Permutation_in id Hpermutation) in Ha.
      apply <- admitted_by_in in Ha. rewrite Ha in Hb. discriminate.
    - apply admitted_by_in in Hb.
      apply (Permutation_in id (Permutation_sym Hpermutation)) in Hb.
      apply <- admitted_by_in in Hb. rewrite Hb in Ha. discriminate. }
  unfold canonical_rows. induction domain as [|id rest IH]; simpl.
  - reflexivity.
  - rewrite (Hmembership id), IH. reflexivity.
Qed.
