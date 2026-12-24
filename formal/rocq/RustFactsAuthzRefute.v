From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The missing-authorization analysis compares guards by their syntax, so
    a site guarded by the same check written through another receiver is
    reported as lacking it. The compiler says which definition each call
    reaches. A guard is re-read as a shape: its nodes in order, with each
    exactly resolved call named by its definition, every node that
    cannot be compared marked so (a call without an exact resolution, an
    identifier not proved to be an immutable parameter), and every
    other node (an operator, a parameter, a name or a literal by its
    text) named so that nodes that differ get different names. A finding
    is set aside when every guard it expects has a witness, and every
    witness of it has exactly the shape of a condition at the finding's
    site.

    A definition is a number, and so is the name of any comparable node
    that is not a call ([Syntax]). [Unresolved] stands for every node
    that cannot be compared. A finding is modelled by the witness shapes of
    each guard it expects and the shapes of the conditions at its site.
    Which conditions those are (the site must lie on the branch taken
    when the condition holds, and a peer site on that of the witness) is
    decided before the model applies: a condition or witness that fails
    it is not in the lists.

    PROPERTY Z0 prop_z0_nothing_is_added_and_order_is_kept ANCHOR split_authz_findings
    PROPERTY Z1 prop_z1_a_finding_is_set_aside_only_when_every_witness_of_every_expected_guard_is_covered ANCHOR every_expected_guard_is_covered
    PROPERTY Z2 prop_z2_a_guard_with_an_uncomparable_node_or_no_resolved_call_is_never_covered ANCHOR guard_shape_is_covered
    PROPERTY Z3 prop_z3_without_a_guard_at_the_site_nothing_is_covered ANCHOR guard_shape_is_covered
    PROPERTY Z4 prop_z4_more_guards_at_the_site_never_uncover_a_guard ANCHOR guard_shape_is_covered
    PROPERTY Z5 prop_z5_a_finding_that_expects_no_guard_always_remains ANCHOR every_expected_guard_is_covered
    PROPERTY Z6 prop_z6_a_covered_guard_has_exactly_the_shape_of_a_guard_at_the_site ANCHOR guard_shape_is_covered
    PROPERTY Z7 prop_z7_a_parameter_is_proved_only_when_every_condition_holds ANCHOR parameter_is_proved *)

Inductive token :=
  | Resolved (definition : nat)
  | Unresolved
  | Syntax (name : nat).

Definition shape := list token.

Lemma token_eq_dec : forall first second : token, {first = second} + {first <> second}.
Proof. decide equality; apply Nat.eq_dec. Qed.

Definition shape_eq_dec : forall first second : shape, {first = second} + {first <> second} :=
  list_eq_dec token_eq_dec.

Definition is_resolved (item : token) : bool :=
  match item with Resolved _ => true | _ => false end.

Definition is_unresolved (item : token) : bool :=
  match item with Unresolved => true | _ => false end.

Definition present (witness : shape) (site_guards : list shape) : bool :=
  if in_dec shape_eq_dec witness site_guards then true else false.

Definition cover (witness : shape) (site_guards : list shape) : bool :=
  existsb is_resolved witness && negb (existsb is_unresolved witness)
  && present witness site_guards.

Definition witnesses := list shape.

Definition guard_is_covered (site_guards : list shape) (guard : witnesses) : bool :=
  match guard with
  | [] => false
  | _ => forallb (fun witness => cover witness site_guards) guard
  end.

Record finding := {
  expected_guards : list witnesses;
  guards_at_site : list shape;
}.

Definition set_aside (found : finding) : bool :=
  match expected_guards found with
  | [] => false
  | guards => forallb (guard_is_covered (guards_at_site found)) guards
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

(** Z1: a finding set aside expects at least one guard, each guard it
    expects has at least one witness, and every witness of every guard
    it expects is covered at the finding's site. One matching peer is
    not enough. *)
Theorem a_finding_is_set_aside_only_when_every_witness_of_every_expected_guard_is_covered :
  forall findings found, In found (refuted findings) ->
  expected_guards found <> [] /\
  forall guard, In guard (expected_guards found) ->
    guard <> [] /\
    forall witness, In witness guard -> cover witness (guards_at_site found) = true.
Proof.
  intros findings found member. unfold refuted in member.
  apply filter_In in member. destruct member as [_ aside].
  unfold set_aside in aside.
  destruct (expected_guards found) as [| first others] eqn:guards; [discriminate |].
  split; [discriminate |].
  intros guard listed.
  rewrite forallb_forall in aside. specialize (aside guard listed).
  unfold guard_is_covered in aside.
  destruct guard as [| head tail]; [discriminate |].
  split; [discriminate |].
  intros witness is_witness.
  rewrite forallb_forall in aside. exact (aside witness is_witness).
Qed.

(** Z2: a guard with a node that cannot be compared is never covered,
    and neither is one without a resolved call, whatever guards the site
    carries. *)
Theorem a_guard_with_an_uncomparable_node_or_no_resolved_call_is_never_covered :
  forall witness site_guards,
  (In Unresolved witness -> cover witness site_guards = false) /\
  (existsb is_resolved witness = false -> cover witness site_guards = false).
Proof.
  intros witness site_guards. unfold cover. split.
  - intro unresolved.
    assert (existsb is_unresolved witness = true) as found.
    { apply existsb_exists. exists Unresolved. split; [exact unresolved | reflexivity]. }
    rewrite found. simpl. rewrite andb_false_r. reflexivity.
  - intro none. rewrite none. reflexivity.
Qed.

(** Z3: when the site has no branch condition, no guard is covered, so
    every finding there remains. *)
Theorem without_a_guard_at_the_site_nothing_is_covered :
  forall witness, cover witness [] = false.
Proof.
  intro witness. unfold cover, present. simpl. apply andb_false_r.
Qed.

(** Z6: a covered guard has exactly the shape of a guard at the site. A
    guard that differs in any node, such as a negation around the check
    or a call of another definition, is therefore not accepted. *)
Theorem a_covered_guard_has_exactly_the_shape_of_a_guard_at_the_site :
  forall witness site_guards,
  cover witness site_guards = true -> In witness site_guards.
Proof.
  intros witness site_guards covered. unfold cover in covered.
  apply andb_true_iff in covered. destruct covered as [_ listed].
  unfold present in listed.
  destruct (in_dec shape_eq_dec witness site_guards) as [member | absent];
    [exact member | discriminate].
Qed.

(** Z4: a guard covered at a site stays covered when the site has more
    branch conditions. *)
Theorem more_guards_at_the_site_never_uncover_a_guard :
  forall witness site_guards more,
  cover witness site_guards = true -> cover witness (more ++ site_guards) = true.
Proof.
  intros witness site_guards more covered.
  pose proof (a_covered_guard_has_exactly_the_shape_of_a_guard_at_the_site
                witness site_guards covered) as member.
  unfold cover in *.
  apply andb_true_iff in covered. destruct covered as [calls _].
  rewrite calls. simpl. unfold present.
  destruct (in_dec shape_eq_dec witness (more ++ site_guards)) as [_ | absent];
    [reflexivity |].
  exfalso. apply absent. apply in_or_app. right. exact member.
Qed.

(** Z5: a finding that expects no guard always remains. *)
Theorem a_finding_that_expects_no_guard_always_remains : forall findings found,
  In found findings -> expected_guards found = [] -> In found (kept findings).
Proof.
  intros findings found member none. unfold kept.
  apply filter_In. split; [exact member |].
  unfold set_aside. rewrite none. reflexivity.
Qed.

(** Whether an identifier in a guard is an immutable, by-value parameter
    is decided from seven observations. The graph's definition-use edges
    do not see a binding made by a pattern or a closure parameter, so the
    compiler's list of declared variables must agree, and that list must
    be complete. *)
Record parameter_evidence := {
  graph_traces_it_to_one_parameter : bool;
  unrecorded_candidates : nat;
  variables_of_that_name : nat;
  declared_at_the_parameter_start : bool;
  type_is_copy : bool;
  plain_scalar_type : bool;
  body_declares_only_variables : bool;
}.

Definition parameter_is_proved (evidence : parameter_evidence) : bool :=
  graph_traces_it_to_one_parameter evidence
  && Nat.eqb (unrecorded_candidates evidence) 0
  && Nat.eqb (variables_of_that_name evidence) 1
  && declared_at_the_parameter_start evidence
  && type_is_copy evidence
  && plain_scalar_type evidence
  && body_declares_only_variables evidence.

(** Z7: a parameter is proved only when the graph traces the identifier
    to one parameter, the variable list is complete, exactly one variable
    has the name (so nothing shadows it), it is bound where the parameter
    starts (so it is not `mut`), its type is Copy and a plain scalar (so
    nothing else can change it), and the body declares only variables
    (so no item or import binds the name instead). *)
Theorem a_parameter_is_proved_only_when_every_condition_holds : forall evidence,
  parameter_is_proved evidence = true <->
  graph_traces_it_to_one_parameter evidence = true /\
  unrecorded_candidates evidence = 0 /\
  variables_of_that_name evidence = 1 /\
  declared_at_the_parameter_start evidence = true /\
  type_is_copy evidence = true /\
  plain_scalar_type evidence = true /\
  body_declares_only_variables evidence = true.
Proof.
  intro evidence. unfold parameter_is_proved.
  rewrite !andb_true_iff, !Nat.eqb_eq. tauto.
Qed.

Print Assumptions nothing_is_added_and_order_is_kept.
Print Assumptions a_finding_is_set_aside_only_when_every_witness_of_every_expected_guard_is_covered.
Print Assumptions a_guard_with_an_uncomparable_node_or_no_resolved_call_is_never_covered.
Print Assumptions without_a_guard_at_the_site_nothing_is_covered.
Print Assumptions more_guards_at_the_site_never_uncover_a_guard.
Print Assumptions a_finding_that_expects_no_guard_always_remains.
Print Assumptions a_covered_guard_has_exactly_the_shape_of_a_guard_at_the_site.
Print Assumptions a_parameter_is_proved_only_when_every_condition_holds.
