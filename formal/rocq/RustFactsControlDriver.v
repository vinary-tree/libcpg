From Stdlib Require Import Bool.Bool Arith.PeanoNat Lia.
From RustFacts Require Import RustFactsFirstSite.

(** T4a2 strengthens the existing first-site admission predicate. It does
    not re-prove rustc, source-map ancestry, supervisor I/O, or Rust code.
    The finite compiler-roster and source refinements remain executable
    driver obligations. *)

Record ControlDriverObservation := {
  site_observation : TerminalObservation;
  control_body_rows : nat;
  control_ledger_rows : nat;
  observed_target_rows : nat;
  emitted_edge_rows : nat;
  scope_and_span_closed : bool;
  control_wire_valid : bool;
  producer_receipt_valid : bool;
  not_cancelled : bool
}.

Definition complete_control_driver (o : ControlDriverObservation) : bool :=
  complete_first_site (site_observation o) &&
  Nat.eqb (control_body_rows o) (body_count (site_observation o)) &&
  Nat.eqb (control_ledger_rows o) (body_count (site_observation o)) &&
  Nat.eqb (observed_target_rows o) (emitted_edge_rows o) &&
  scope_and_span_closed o && control_wire_valid o &&
  producer_receipt_valid o && not_cancelled o.

Theorem control_complete_refines_first_site : forall o,
  complete_control_driver o = true ->
  complete_first_site (site_observation o) = true.
Proof.
  intros o H. unfold complete_control_driver in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Theorem control_complete_exact_rows : forall o,
  complete_control_driver o = true ->
  control_body_rows o = body_count (site_observation o) /\
  control_ledger_rows o = body_count (site_observation o) /\
  observed_target_rows o = emitted_edge_rows o.
Proof.
  intros o H. unfold complete_control_driver in H.
  repeat rewrite andb_true_iff in H.
  repeat rewrite Nat.eqb_eq in H. tauto.
Qed.

Theorem control_complete_requires_authority : forall o,
  complete_control_driver o = true ->
  full_compilation_success (site_observation o) = true /\
  identity_checked (site_observation o) = true /\
  source_checked (site_observation o) = true /\
  within_caps (site_observation o) = true /\
  scope_and_span_closed o = true /\
  control_wire_valid o = true /\
  producer_receipt_valid o = true /\
  not_cancelled o = true.
Proof.
  intros o H. apply control_complete_refines_first_site in H as Hsite.
  apply complete_first_site_sound in Hsite.
  unfold complete_control_driver in H.
  repeat rewrite andb_true_iff in H. tauto.
Qed.

Theorem dropped_edge_forbids_complete : forall o,
  observed_target_rows o <> emitted_edge_rows o ->
  complete_control_driver o = false.
Proof.
  intros o Hneq.
  destruct (complete_control_driver o) eqn:Hcomplete; [|reflexivity].
  apply control_complete_exact_rows in Hcomplete. tauto.
Qed.

Theorem dropped_ledger_forbids_complete : forall o,
  control_ledger_rows o <> body_count (site_observation o) ->
  complete_control_driver o = false.
Proof.
  intros o Hneq.
  destruct (complete_control_driver o) eqn:Hcomplete; [|reflexivity].
  apply control_complete_exact_rows in Hcomplete. tauto.
Qed.

Theorem cancellation_forbids_complete : forall o,
  not_cancelled o = false -> complete_control_driver o = false.
Proof.
  intros o Hcancel. unfold complete_control_driver.
  rewrite Hcancel. repeat rewrite andb_false_r. reflexivity.
Qed.

Theorem failed_compilation_forbids_control_complete : forall o,
  full_compilation_success (site_observation o) = false ->
  complete_control_driver o = false.
Proof.
  intros o Hfailed.
  unfold complete_control_driver.
  rewrite (failed_compiler_forbids_complete _ Hfailed).
  reflexivity.
Qed.

(** Closed invocation-mode grammar for an additional pinned abort witness.
    [DefaultUnwind] emits the existing fixed argv. [ExplicitAbort] adds only
    the fixed [-C panic=abort] pair. This proves separation of the typed
    alternatives, not collision resistance of the wire's digest or rustc
    semantics. The executable test checks the actual argv/identity path. *)
Inductive PanicProfile := DefaultUnwind | ExplicitAbort.

Definition panic_profile_tag (p : PanicProfile) : nat :=
  match p with DefaultUnwind => 0 | ExplicitAbort => 1 end.

Theorem panic_profile_tag_injective : forall a b,
  panic_profile_tag a = panic_profile_tag b -> a = b.
Proof.
  destruct a, b; simpl; intros H; try reflexivity; discriminate.
Qed.
(* PROPERTY P0 prop_p0_panic_profile_fixed_argv_is_distinct ANCHOR compiler_argv *)

(** The lexer may admit an [extern] token only when the next two
    nontrivia tokens are the exact C ABI literal and [fn]. A foreign block
    or an [extern crate] cannot satisfy this pair. *)
Inductive ExternFollower := CAbiLiteral | FunctionKeyword | ForeignBlock | OtherFollower.

Definition admitted_extern_followers (first second : ExternFollower) : bool :=
  match first, second with CAbiLiteral, FunctionKeyword => true | _, _ => false end.

Theorem admitted_extern_is_local_c_function : forall first second,
  admitted_extern_followers first second = true ->
  first = CAbiLiteral /\ second = FunctionKeyword.
Proof.
  destruct first, second; simpl; intros H; try discriminate; auto.
Qed.
(* PROPERTY P1 prop_p1_extern_lexer_admits_only_local_c_abi_function_pair ANCHOR reject_external_constructs *)
