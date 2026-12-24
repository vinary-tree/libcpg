From Stdlib Require Import Bool.Bool Arith.PeanoNat Lia.

(** The driver decides, for each call terminator and each variable of a
    body, whether to emit a resolution row and what it says. The decision
    is a function of a few observations; this model states its properties.

    Call kinds: 1 static, 2 trait method resolved to an impl's method,
    3 trait method resolved to the body the trait provides, 4 virtual,
    5 generic, 6 builtin, 7 indirect, 8 unresolved. Type codes: 1 holds,
    2 does not hold, 3 undecided.

    PROPERTY D0 prop_d0_a_call_is_excluded_exactly_when_its_span_is_not_admitted ANCHOR classify_call
    PROPERTY D1 prop_d1_an_exact_kind_needs_a_function_or_one_selected_impl ANCHOR classify_call
    PROPERTY D2 prop_d2_selection_matters_only_for_a_trait_method ANCHOR classify_call
    PROPERTY D3 prop_d3_candidates_are_complete_only_when_every_definition_is_emitted ANCHOR candidates_complete
    PROPERTY D4 prop_d4_an_undecidable_type_is_reported_as_undecided ANCHOR classify_local_type
    PROPERTY D5 prop_d5_every_emitted_call_row_obeys_the_rules_of_its_kind ANCHOR call_row *)

Inductive Callee := Value | Intrinsic | Function | TraitMethod.

Inductive Selection :=
  | NotAsked
  | Implementation (overrides : bool)
  | Object
  | Bound
  | Builtin
  | Failed.

Definition classify (span_bounded : bool) (callee : Callee) (selection : Selection)
  : option nat :=
  if negb span_bounded then None else
  Some match callee with
       | Value => 7
       | Intrinsic => 6
       | Function => 1
       | TraitMethod =>
           match selection with
           | Implementation true => 2
           | Implementation false => 3
           | Object => 4
           | Bound => 5
           | Builtin => 6
           | NotAsked | Failed => 8
           end
       end.

(** D0: a call is excluded exactly when its span is not admitted; every
    other call is emitted, whatever the compiler answered. *)
Theorem a_call_is_excluded_exactly_when_its_span_is_not_admitted :
  forall span_bounded callee selection,
  classify span_bounded callee selection = None <-> span_bounded = false.
Proof.
  intros [] callee selection; unfold classify; simpl; split; intro fact;
    try reflexivity; try discriminate.
Qed.

(** D1: a row names one reached definition only when the callee is a plain
    function or the compiler selected one impl for a trait method. *)
Theorem an_exact_kind_needs_a_function_or_one_selected_impl :
  forall span_bounded callee selection kind,
  classify span_bounded callee selection = Some kind ->
  kind = 1 \/ kind = 2 \/ kind = 3 ->
  callee = Function \/
  (callee = TraitMethod /\ exists overrides, selection = Implementation overrides).
Proof.
  intros [] callee selection kind emitted exact; unfold classify in emitted;
    simpl in emitted; [| discriminate].
  destruct callee; injection emitted as emitted; subst;
    try (destruct exact as [one | [two | three]]; discriminate).
  - left. reflexivity.
  - right. split; [reflexivity |].
    destruct selection as [| [] | | | |];
      try (destruct exact as [one | [two | three]]; discriminate);
      eexists; reflexivity.
Qed.

(** D2: the compiler's selection changes the row only for a trait method. *)
Theorem selection_matters_only_for_a_trait_method :
  forall span_bounded callee first second,
  callee <> TraitMethod ->
  classify span_bounded callee first = classify span_bounded callee second.
Proof.
  intros span_bounded [] first second other; try reflexivity. contradiction.
Qed.

Definition open (kind : nat) : bool := (kind =? 4) || (kind =? 5).

(** [visible] distinct definitions were found among the implementations the
    compiler can see; [emitted] of them are written in the admitted file. *)
Definition complete (kind visible emitted : nat) (truncated : bool) : bool :=
  open kind && negb truncated && (emitted =? visible).

(** D3: the candidate list is flagged complete only for an open call whose
    scan was not cut short and whose every visible definition was emitted.
    One definition outside the admitted file is enough to withhold it. *)
Theorem candidates_are_complete_only_when_every_definition_is_emitted :
  forall kind visible emitted truncated,
  complete kind visible emitted truncated = true <->
  open kind = true /\ truncated = false /\ emitted = visible.
Proof.
  intros kind visible emitted truncated. unfold complete.
  rewrite !andb_true_iff, negb_true_iff, Nat.eqb_eq. tauto.
Qed.

Theorem a_definition_outside_the_file_withholds_completeness :
  forall kind visible emitted truncated,
  emitted < visible -> complete kind visible emitted truncated = false.
Proof.
  intros kind visible emitted truncated fewer. unfold complete.
  replace (emitted =? visible) with false by (symmetry; apply Nat.eqb_neq; lia).
  apply andb_false_r.
Qed.

Inductive Answer := Yes | No | Unknown.

Definition code (holds : bool) : nat := if holds then 1 else 2.

Definition answer_code (answer : Answer) : nat :=
  match answer with Yes => 1 | No => 2 | Unknown => 3 end.

(** The four codes of a variable: Copy, Send, Sync, needs dropping. *)
Definition classify_local (declaration_bounded decidable copy : bool)
    (send sync : Answer) (needs_drop : bool) : option (nat * nat * nat * nat) :=
  if negb declaration_bounded then None
  else if negb decidable then Some (3, 3, 3, 3)
  else Some (code copy, answer_code send, answer_code sync, code needs_drop).

(** D4: a variable is excluded exactly when its binding is not admitted; a
    type that cannot be decided at this compiler phase is reported as
    undecided in all four properties; and a decidable type always gets a
    definite answer for Copy and for needing a drop. *)
Theorem an_undecidable_type_is_reported_as_undecided :
  forall copy send sync needs_drop,
  classify_local true false copy send sync needs_drop = Some (3, 3, 3, 3).
Proof. reflexivity. Qed.

Theorem a_variable_is_excluded_exactly_when_its_binding_is_not_admitted :
  forall declaration_bounded decidable copy send sync needs_drop,
  classify_local declaration_bounded decidable copy send sync needs_drop = None <->
  declaration_bounded = false.
Proof.
  intros [] [] copy send sync needs_drop; unfold classify_local; simpl; split;
    intro fact; try reflexivity; try discriminate.
Qed.

Theorem a_decidable_type_has_definite_copy_and_drop_answers :
  forall copy send sync needs_drop a b c d,
  classify_local true true copy send sync needs_drop = Some (a, b, c, d) ->
  (a = 1 <-> copy = true) /\ (a = 2 <-> copy = false) /\
  (d = 1 <-> needs_drop = true) /\ (d = 2 <-> needs_drop = false).
Proof.
  intros [] send sync [] a b c d emitted; unfold classify_local in emitted;
    simpl in emitted; injection emitted as first second third fourth; subst;
    repeat split; intro fact; try reflexivity; try discriminate.
Qed.

(** The row the driver builds. A definition is a number; 0 names none.
    [reached] is the definition the scan found, if any. *)
Record Row := {
  kind : nat;
  trait_method : bool;
  declared : nat;
  resolved : nat
}.

Definition exact (kind : nat) : bool := (kind =? 1) || (kind =? 2) || (kind =? 3).

Definition call_row (kind : nat) (trait_method : bool) (declared : nat)
    (reached : option nat) : Row :=
  {| kind := kind;
     trait_method := trait_method;
     declared := declared;
     resolved := match reached with
                 | Some definition => if exact kind then definition else 0
                 | None => 0
                 end |}.

(** The kind rules of the wire format (RustFactsResolutionWire.v,
    [kind_rules]), restated over this record. *)
Definition kind_rules (row : Row) : bool :=
  let named := negb (declared row =? 0) in
  let reached := negb (resolved row =? 0) in
  match kind row with
  | 1 => named && negb (trait_method row) && (resolved row =? declared row)
  | 2 => named && trait_method row && reached && negb (resolved row =? declared row)
  | 3 => named && trait_method row && (resolved row =? declared row)
  | 4 | 5 => named && trait_method row && negb reached
  | 6 | 8 => named && negb reached
  | 7 => negb named && negb (trait_method row) && negb reached
  | _ => false
  end.

(** What the scan observes, as a consistent whole: the callee, the
    selection, the definition named at the call ([declared], 0 exactly for
    a value) and the definition reached ([reached]). *)
Definition consistent (callee : Callee) (selection : Selection)
    (declared : nat) (reached : option nat) : Prop :=
  match callee with
  | Value => declared = 0 /\ reached = None
  | Intrinsic => declared <> 0 /\ reached = None
  | Function => declared <> 0 /\ reached = Some declared
  | TraitMethod =>
      declared <> 0 /\
      match selection with
      | Implementation true =>
          exists definition, reached = Some definition /\ definition <> 0 /\
                             definition <> declared
      | Implementation false => reached = Some declared
      | _ => reached = None
      end
  end.

Definition is_trait_method (callee : Callee) : bool :=
  match callee with TraitMethod => true | _ => false end.

(** D5: every row the driver emits obeys the wire format's rules for its
    kind, so a correct scan never produces a file the decoder refuses. *)
Theorem every_emitted_call_row_obeys_the_rules_of_its_kind :
  forall callee selection declared reached emitted_kind,
  consistent callee selection declared reached ->
  classify true callee selection = Some emitted_kind ->
  kind_rules (call_row emitted_kind (is_trait_method callee) declared reached) = true.
Proof.
  intros callee selection declared reached emitted_kind observed emitted.
  unfold classify in emitted. simpl in emitted. injection emitted as emitted. subst.
  destruct callee; simpl in observed.
  - destruct observed as [none unreached]. subst. reflexivity.
  - destruct observed as [some unreached]. subst. unfold kind_rules. simpl.
    apply Nat.eqb_neq in some. rewrite some. reflexivity.
  - destruct observed as [some same]. subst. unfold kind_rules. simpl.
    apply Nat.eqb_neq in some. rewrite some, Nat.eqb_refl. reflexivity.
  - destruct observed as [some outcome]. apply Nat.eqb_neq in some.
    destruct selection as [| [] | | | |]; unfold kind_rules; simpl.
    + subst. simpl. rewrite some. reflexivity.
    + destruct outcome as (definition & found & nonzero & differs). subst. simpl.
      apply Nat.eqb_neq in nonzero. apply Nat.eqb_neq in differs.
      rewrite some, nonzero, differs. reflexivity.
    + subst. simpl. rewrite some, Nat.eqb_refl. reflexivity.
    + subst. simpl. rewrite some. reflexivity.
    + subst. simpl. rewrite some. reflexivity.
    + subst. simpl. rewrite some. reflexivity.
    + subst. simpl. rewrite some. reflexivity.
Qed.

Print Assumptions a_call_is_excluded_exactly_when_its_span_is_not_admitted.
Print Assumptions an_exact_kind_needs_a_function_or_one_selected_impl.
Print Assumptions selection_matters_only_for_a_trait_method.
Print Assumptions candidates_are_complete_only_when_every_definition_is_emitted.
Print Assumptions a_definition_outside_the_file_withholds_completeness.
Print Assumptions an_undecidable_type_is_reported_as_undecided.
Print Assumptions a_variable_is_excluded_exactly_when_its_binding_is_not_admitted.
Print Assumptions a_decidable_type_has_definite_copy_and_drop_answers.
Print Assumptions every_emitted_call_row_obeys_the_rules_of_its_kind.
