From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The missing-authorization analysis compares guards by their syntax, so
    a site guarded by the same check written through another expression
    is reported as lacking it. The compiler says which definition each
    call reaches. A finding is set aside when every guard it expects has a
    witness whose calls all reach definitions that calls guarding the
    site also reach.

    A definition is a number. A witness is the list of its calls, each the
    definition it was resolved to or nothing. A finding is modelled by the
    witnesses of each guard it expects and the definitions reached by the
    calls guarding its site.

    PROPERTY Z0 prop_z0_nothing_is_added_and_order_is_kept ANCHOR split_authz_findings
    PROPERTY Z1 prop_z1_a_finding_is_set_aside_only_when_every_expected_guard_has_a_covered_witness ANCHOR every_expected_guard_is_covered
    PROPERTY Z2 prop_z2_a_guard_with_an_unresolved_call_or_no_call_is_never_covered ANCHOR resolved_guards_cover
    PROPERTY Z3 prop_z3_without_resolved_calls_at_the_site_nothing_is_covered ANCHOR resolved_guards_cover
    PROPERTY Z4 prop_z4_more_calls_at_the_site_never_uncover_a_guard ANCHOR resolved_guards_cover
    PROPERTY Z5 prop_z5_a_finding_that_expects_no_guard_always_remains ANCHOR every_expected_guard_is_covered *)

Definition reached (present : list nat) (call : option nat) : bool :=
  match call with
  | Some definition => existsb (Nat.eqb definition) present
  | None => false
  end.

Definition cover (expected : list (option nat)) (present : list nat) : bool :=
  match expected with
  | [] => false
  | _ => forallb (reached present) expected
  end.

Definition witnesses := list (list (option nat)).

Definition guard_is_covered (present : list nat) (guard : witnesses) : bool :=
  existsb (fun witness => cover witness present) guard.

Record finding := {
  expected_guards : list witnesses;
  present_at_site : list nat;
}.

Definition set_aside (found : finding) : bool :=
  match expected_guards found with
  | [] => false
  | guards => forallb (guard_is_covered (present_at_site found)) guards
  end.

Definition refuted (findings : list finding) : list finding := filter set_aside findings.
Definition kept (findings : list finding) : list finding :=
  filter (fun found => negb (set_aside found)) findings.

(** Z0: the two lists hold exactly the input findings, each in one list,
    and each list is the input restricted to its findings. *)
Theorem nothing_is_added_and_order_is_kept : forall findings,
  length (refuted findings) + length (kept findings) = length findings /\
  (forall found, In found findings <-> In found (refuted findings) \/ In found (kept findings)) /\
  (forall found, ~ (In found (refuted findings) /\ In found (kept findings))).
Proof.
  intro findings. unfold refuted, kept. split; [| split].
  - induction findings as [| found rest hypothesis]; simpl; [reflexivity |].
    destruct (set_aside found); simpl; lia.
  - intro found. rewrite !filter_In, negb_true_iff.
    destruct (set_aside found); tauto.
  - intros found [aside remains].
    apply filter_In in aside. apply filter_In in remains.
    destruct aside as [_ aside]. destruct remains as [_ remains].
    rewrite aside in remains. discriminate.
Qed.

(** Z1: a finding set aside expects at least one guard, and each guard it
    expects has a witness that is covered at the finding's site. *)
Theorem a_finding_is_set_aside_only_when_every_expected_guard_has_a_covered_witness :
  forall findings found, In found (refuted findings) ->
  expected_guards found <> [] /\
  forall guard, In guard (expected_guards found) ->
    exists witness, In witness guard /\ cover witness (present_at_site found) = true.
Proof.
  intros findings found member. unfold refuted in member.
  apply filter_In in member. destruct member as [_ aside].
  unfold set_aside in aside.
  destruct (expected_guards found) as [| first others] eqn:guards; [discriminate |].
  split; [discriminate |].
  intros guard listed.
  rewrite forallb_forall in aside. specialize (aside guard listed).
  unfold guard_is_covered in aside. apply existsb_exists in aside.
  destruct aside as [witness [is_witness covered]].
  exists witness. split; [exact is_witness | exact covered].
Qed.

(** Z2: a guard without a call is never covered, and neither is one with
    a call the compiler did not resolve. *)
Theorem a_guard_with_an_unresolved_call_or_no_call_is_never_covered :
  forall expected present,
  cover [] present = false /\
  (In None expected -> cover expected present = false).
Proof.
  intros expected present. split; [reflexivity |].
  intro unresolved. unfold cover.
  destruct expected as [| first others]; [reflexivity |].
  apply not_true_is_false. intro covered.
  rewrite forallb_forall in covered. specialize (covered None unresolved).
  discriminate.
Qed.

(** Z3: when no call guarding the site is resolved, no guard is covered,
    so every finding remains. *)
Theorem without_resolved_calls_at_the_site_nothing_is_covered :
  forall expected, cover expected [] = false.
Proof.
  intro expected. unfold cover.
  destruct expected as [| first others]; [reflexivity |].
  simpl. destruct first as [definition |]; reflexivity.
Qed.

(** Z4: a guard covered at a site stays covered when more calls guard it. *)
Theorem more_calls_at_the_site_never_uncover_a_guard :
  forall expected present more,
  cover expected present = true -> cover expected (more ++ present) = true.
Proof.
  intros expected present more covered. unfold cover in *.
  destruct expected as [| first others]; [discriminate |].
  rewrite forallb_forall in *. intros call listed.
  specialize (covered call listed). unfold reached in *.
  destruct call as [definition |]; [| discriminate].
  rewrite existsb_app. rewrite covered. apply orb_true_r.
Qed.

(** Z5: a finding that expects no guard always remains. *)
Theorem a_finding_that_expects_no_guard_always_remains : forall findings found,
  In found findings -> expected_guards found = [] -> In found (kept findings).
Proof.
  intros findings found member none. unfold kept.
  apply filter_In. split; [exact member |].
  unfold set_aside. rewrite none. reflexivity.
Qed.

Print Assumptions nothing_is_added_and_order_is_kept.
Print Assumptions a_finding_is_set_aside_only_when_every_expected_guard_has_a_covered_witness.
Print Assumptions a_guard_with_an_unresolved_call_or_no_call_is_never_covered.
Print Assumptions without_resolved_calls_at_the_site_nothing_is_covered.
Print Assumptions more_calls_at_the_site_never_uncover_a_guard.
Print Assumptions a_finding_that_expects_no_guard_always_remains.
