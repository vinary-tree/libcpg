From Stdlib Require Import Bool.Bool Arith.PeanoNat Lists.List Sorting.Permutation Lia.
Import ListNotations.

(** A compiler-independent model of the v2 control-wire admission boundary.
    The theorems concern row shape, closure and decision logic, not the
    correctness of rustc or of the Rust implementation. Pinned compiler
    fixtures and generated properties establish those separate refinements. *)

Record ControlObservation := {
  v2_header : bool;
  domains_exact : bool;
  identity_bound : bool;
  roster_bijection : bool;
  scope_tree_closed : bool;
  block_site_partition : bool;
  typed_edges_closed : bool;
  span_chains_closed : bool;
  ledgers_equal_rows : bool;
  canonical_unique : bool
}.

Definition complete_control (o : ControlObservation) : bool :=
  v2_header o && domains_exact o && identity_bound o &&
  roster_bijection o && scope_tree_closed o && block_site_partition o &&
  typed_edges_closed o && span_chains_closed o &&
  ledgers_equal_rows o && canonical_unique o.

(** PROPERTY C0 prop_c0_version_domains ANCHOR decode *)
Theorem c0_complete_requires_exact_v2_domains : forall o,
  complete_control o = true ->
  v2_header o = true /\ domains_exact o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

(** PROPERTY C1 prop_c1_identity ANCHOR synthetic_v1 *)
Theorem c1_complete_requires_identity : forall o,
  complete_control o = true -> identity_bound o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

(** PROPERTY C2 prop_c2_roster_remap ANCHOR canonicalize *)
Theorem c2_complete_requires_roster : forall o,
  complete_control o = true -> roster_bijection o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Lemma c2_canonical_ids_no_duplicates : forall n,
  NoDup (seq 0 n).
Proof.
  intro n. apply seq_NoDup.
Qed.

(** PROPERTY C3 prop_c3_scopes ANCHOR validate *)
Theorem c3_complete_requires_scope_tree : forall o,
  complete_control o = true -> scope_tree_closed o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Definition flat_statement_indices (counts : list nat) : list nat :=
  concat (map (seq 0) counts).

(** PROPERTY C4 prop_c4_partition_site ANCHOR validate_site_join *)
Theorem c4_statement_partition_count : forall counts,
  length (flat_statement_indices counts) = fold_right Nat.add 0 counts.
Proof.
  induction counts as [|n rest IH]; [reflexivity|].
  change (length (seq 0 n ++ flat_statement_indices rest) =
          n + fold_right Nat.add 0 rest).
  rewrite length_app, length_seq, IH. reflexivity.
Qed.

Theorem c4_complete_requires_partition : forall o,
  complete_control o = true -> block_site_partition o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Inductive TermKind :=
  | Goto | SwitchInt | UnwindResume | UnwindTerminate | Return
  | Unreachable | Drop | Call | TailCall | Assert | Yield
  | CoroutineDrop | FalseEdge | FalseUnwind | InlineAsm.

Record TermObservation := {
  term_kind : TermKind;
  switch_case_count : nat;
  has_async_drop : bool;
  has_call_return : bool;
  has_yield_drop : bool;
  asm_target_count : nat;
  has_unwind_cleanup : bool
}.

Definition observed_target_count (t : TermObservation) : nat :=
  match term_kind t with
  | Goto | Assert | FalseUnwind => 1
  | SwitchInt => S (switch_case_count t)
  | Drop => 1 + Nat.b2n (has_async_drop t)
  | Call => Nat.b2n (has_call_return t)
  | Yield => 1 + Nat.b2n (has_yield_drop t)
  | FalseEdge => 2
  | InlineAsm => asm_target_count t
  | UnwindResume | UnwindTerminate | Return | Unreachable
  | TailCall | CoroutineDrop => 0
  end.

Definition target_indices (t : TermObservation) : list nat :=
  seq 0 (observed_target_count t).

Definition all_edge_indices (t : TermObservation) : list nat :=
  target_indices t ++
  if has_unwind_cleanup t then [observed_target_count t] else [].

(** PROPERTY C5 prop_c5_edges ANCHOR check_edges *)
Theorem c5_target_count_exact : forall t,
  length (target_indices t) = observed_target_count t.
Proof.
  intro t. unfold target_indices. apply length_seq.
Qed.

Theorem c5_cleanup_distinct_from_targets : forall t,
  length (all_edge_indices t) =
  observed_target_count t + Nat.b2n (has_unwind_cleanup t).
Proof.
  intro t. unfold all_edge_indices.
  rewrite length_app, c5_target_count_exact.
  destruct (has_unwind_cleanup t); simpl; lia.
Qed.

Theorem c5_complete_requires_typed_edges : forall o,
  complete_control o = true -> typed_edges_closed o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Definition span_depths (frame_count : nat) : list nat := seq 0 frame_count.

(** PROPERTY C6 prop_c6_span_chains ANCHOR validate_spans *)
Theorem c6_finite_contiguous_depths : forall frame_count,
  length (span_depths frame_count) = frame_count /\
  NoDup (span_depths frame_count).
Proof.
  intro frame_count. unfold span_depths.
  split; [apply length_seq | apply seq_NoDup].
Qed.

Theorem c6_complete_requires_closed_spans : forall o,
  complete_control o = true -> span_chains_closed o = true.
Proof.
  intros o H. unfold complete_control in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Record CountObservation := {
  visited : nat;
  emitted : nat;
  row_count : nat
}.

Definition count_complete (c : CountObservation) : bool :=
  Nat.eqb (visited c) (emitted c) && Nat.eqb (emitted c) (row_count c).

(** PROPERTY C7 prop_c7_ledgers ANCHOR validate *)
Theorem c7_count_complete_exact : forall c,
  count_complete c = true ->
  visited c = emitted c /\ emitted c = row_count c.
Proof.
  intros c H. unfold count_complete in H.
  rewrite andb_true_iff in H.
  destruct H as [Hv He].
  apply Nat.eqb_eq in Hv. apply Nat.eqb_eq in He. auto.
Qed.

Theorem c7_missing_row_rejected : forall c,
  emitted c <> row_count c -> count_complete c = false.
Proof.
  intros c Hneq.
  destruct (count_complete c) eqn:Hc; [|reflexivity].
  apply c7_count_complete_exact in Hc. tauto.
Qed.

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

(** PROPERTY C8 prop_c8_permutation_bytes ANCHOR canonicalize *)
Theorem c8_canonical_membership_permutation : forall domain a b,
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
