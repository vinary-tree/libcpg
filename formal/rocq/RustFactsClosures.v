From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Closure captures and suspension points are attached to graph nodes, and
    a variable is reported as in scope across a suspension. This model
    states when a row is admitted, where a capture is placed, and the rule
    that decides "in scope across".

    Capture modes: 1 by value, 2 shared reference, 3 unique reference,
    4 mutable reference. A range is a pair of byte offsets; [source] is the
    length of the source text and [bodies] the number of bodies in the file.

    PROPERTY C0 prop_c0_admitted_capture_is_typed_and_in_source ANCHOR admit_capture
    PROPERTY C1 prop_c1_admitted_suspension_is_in_source ANCHOR admit_suspension
    PROPERTY C2 prop_c2_a_capture_is_attached_or_compiler_only ANCHOR place_capture
    PROPERTY C3 prop_c3_scope_rule_equals_its_definition ANCHOR scope_spans_suspension
    PROPERTY C4 prop_c4_listed_variables_are_exactly_those_in_scope ANCHOR variables_in_scope_across_suspensions
    PROPERTY C5 prop_c5_facts_for_other_source_match_nothing ANCHOR join_captures *)

Definition in_source (source first last : nat) : bool :=
  (first <? last) && (last <=? source).

Lemma in_source_spec : forall source first last,
  in_source source first last = true <-> first < last /\ last <= source.
Proof.
  intros source first last. unfold in_source.
  rewrite andb_true_iff, Nat.ltb_lt, Nat.leb_le. tauto.
Qed.

Record CaptureRow := {
  capture_body : nat;
  capture_mode : nat;
  use_first : nat;
  use_last : nat;
  binding_first : nat;
  binding_last : nat;
  closure_first : nat;
  closure_last : nat
}.

Definition capture_admitted (source bodies : nat) (row : CaptureRow) : bool :=
  (capture_body row <? bodies)
  && (1 <=? capture_mode row) && (capture_mode row <=? 4)
  && in_source source (use_first row) (use_last row)
  && in_source source (binding_first row) (binding_last row)
  && in_source source (closure_first row) (closure_last row).

(** C0: an admitted capture names a body of the file, has a registered
    mode, and its three ranges are non-empty and inside the source text. *)
Theorem admitted_capture_is_typed_and_in_source : forall source bodies row,
  capture_admitted source bodies row = true <->
  capture_body row < bodies /\
  1 <= capture_mode row <= 4 /\
  (use_first row < use_last row /\ use_last row <= source) /\
  (binding_first row < binding_last row /\ binding_last row <= source) /\
  (closure_first row < closure_last row /\ closure_last row <= source).
Proof.
  intros source bodies row. unfold capture_admitted.
  rewrite !andb_true_iff, !in_source_spec, Nat.ltb_lt, !Nat.leb_le. tauto.
Qed.

Record SuspensionRow := {
  suspension_body : nat;
  suspension_first : nat;
  suspension_last : nat
}.

Definition suspension_admitted (source bodies : nat) (row : SuspensionRow) : bool :=
  (suspension_body row <? bodies)
  && in_source source (suspension_first row) (suspension_last row).

(** C1: an admitted suspension names a body of the file and a non-empty
    range of the source text. *)
Theorem admitted_suspension_is_in_source : forall source bodies row,
  suspension_admitted source bodies row = true <->
  suspension_body row < bodies /\
  suspension_first row < suspension_last row /\ suspension_last row <= source.
Proof.
  intros source bodies row. unfold suspension_admitted.
  rewrite andb_true_iff, in_source_spec, Nat.ltb_lt. tauto.
Qed.

(** A capture carries the node found for its closure range and the node
    found for its binding range, each [None] unless exactly one node has
    that range. *)
Definition Resolved : Type := (option nat * option nat)%type.

Definition is_attached (capture : Resolved) : bool :=
  match capture with
  | (Some _, Some _) => true
  | _ => false
  end.

(** C2: a capture is attached exactly when both nodes were found, and the
    attached and compiler-only captures partition the captures. *)
Theorem a_capture_is_attached_exactly_when_both_nodes_were_found :
  forall capture,
  is_attached capture = true <->
  exists closure variable, capture = (Some closure, Some variable).
Proof.
  intros [[closure |] [variable |]]; simpl; split; intro found;
    try discriminate found;
    try (destruct found as (one & two & same); discriminate same).
  - exists closure, variable. reflexivity.
  - reflexivity.
Qed.

Theorem a_capture_is_attached_or_compiler_only : forall captures,
  length (filter is_attached captures)
  + length (filter (fun capture => negb (is_attached capture)) captures)
  = length captures.
Proof.
  induction captures as [| capture rest hypothesis]; [reflexivity |].
  simpl. destruct (is_attached capture); simpl; lia.
Qed.

(** The scope rule. [scope_end] is one past the last storage-end or drop
    point reported for the variable in the suspending body, if any. *)
Definition spans (declared : nat) (scope_end : option nat)
    (suspension_start suspension_end : nat) : bool :=
  (declared <=? suspension_start)
  && match scope_end with
     | Some finish => suspension_end <=? finish
     | None => true
     end.

(** C3: the rule holds exactly when the variable was declared before the
    suspension and no reported end precedes the end of the suspension. *)
Theorem scope_rule_equals_its_definition :
  forall declared scope_end suspension_start suspension_end,
  spans declared scope_end suspension_start suspension_end = true <->
  declared <= suspension_start /\
  (forall finish, scope_end = Some finish -> suspension_end <= finish).
Proof.
  intros declared [finish |] suspension_start suspension_end; unfold spans;
    rewrite andb_true_iff, Nat.leb_le.
  - rewrite Nat.leb_le. split.
    + intros [before within]. split; [exact before |].
      intros other same. injection same as same. subst. exact within.
    + intros [before within]. split; [exact before | apply within; reflexivity].
  - split.
    + intros [before _]. split; [exact before |]. intros other same. discriminate same.
    + intros [before _]. split; [exact before | reflexivity].
Qed.

Theorem a_variable_declared_after_the_suspension_is_not_in_scope :
  forall declared scope_end suspension_start suspension_end,
  suspension_start < declared ->
  spans declared scope_end suspension_start suspension_end = false.
Proof.
  intros declared scope_end suspension_start suspension_end later. unfold spans.
  apply andb_false_iff. left. apply Nat.leb_gt. exact later.
Qed.

Theorem a_variable_whose_scope_ended_is_not_in_scope :
  forall declared finish suspension_start suspension_end,
  finish < suspension_end ->
  spans declared (Some finish) suspension_start suspension_end = false.
Proof.
  intros declared finish suspension_start suspension_end ended. unfold spans.
  apply andb_false_iff. right. apply Nat.leb_gt. exact ended.
Qed.

(** A variable as seen from one body: the end of its binding, and its
    scope end in that body. [None] for the whole entry means the variable
    has no event in that body. *)
Definition ScopedVariable : Type := (nat * option (nat * option nat))%type.

Definition listed (suspension_start suspension_end : nat) (variable : ScopedVariable) : bool :=
  match snd variable with
  | Some (declared, scope_end) => spans declared scope_end suspension_start suspension_end
  | None => false
  end.

(** C4: the variables listed for a suspension are exactly the matched
    variables that have an event in the suspending body and satisfy the
    scope rule there. *)
Theorem listed_variables_are_exactly_those_in_scope :
  forall suspension_start suspension_end variables variable,
  In variable (filter (listed suspension_start suspension_end) variables) <->
  In variable variables /\
  exists declared scope_end,
    snd variable = Some (declared, scope_end) /\
    spans declared scope_end suspension_start suspension_end = true.
Proof.
  intros suspension_start suspension_end variables [node [[declared scope_end] |]];
    rewrite filter_In; unfold listed; simpl; split.
  - intros [present rule]. split; [exact present |]. exists declared, scope_end. split; [reflexivity | exact rule].
  - intros [present (other & finish & same & rule)]. split; [exact present |].
    injection same as same_declared same_end. subst. exact rule.
  - intros [_ impossible]. discriminate impossible.
  - intros [_ (other & finish & same & _)]. discriminate same.
Qed.

(** The joins run only when the facts describe the text the graph was built
    from. *)
Definition joined (describes : bool) (captures : list Resolved) (capture : Resolved) : Prop :=
  describes = true /\ In capture (filter is_attached captures).

(** C5: captures for other text are attached to nothing. *)
Theorem facts_for_other_source_match_nothing : forall captures capture,
  ~ joined false captures capture.
Proof.
  intros captures capture [describes _]. discriminate describes.
Qed.

Print Assumptions in_source_spec.
Print Assumptions admitted_capture_is_typed_and_in_source.
Print Assumptions admitted_suspension_is_in_source.
Print Assumptions a_capture_is_attached_exactly_when_both_nodes_were_found.
Print Assumptions a_capture_is_attached_or_compiler_only.
Print Assumptions scope_rule_equals_its_definition.
Print Assumptions a_variable_declared_after_the_suspension_is_not_in_scope.
Print Assumptions a_variable_whose_scope_ended_is_not_in_scope.
Print Assumptions listed_variables_are_exactly_those_in_scope.
Print Assumptions facts_for_other_source_match_nothing.
