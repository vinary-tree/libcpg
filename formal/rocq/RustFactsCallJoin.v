From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** libcpg attaches each call resolution to a call node and answers "what
    can this call run?". This model states what the answer may claim.

    Call kinds: 1 static, 2 trait method resolved to an impl's method,
    3 trait method resolved to the body the trait provides, 4 virtual,
    5 generic, 6 builtin, 7 indirect, 8 unresolved. A graph node is a
    number.

    PROPERTY G0 prop_g0_each_call_gets_exactly_its_own_candidates ANCHOR candidate_offsets
    PROPERTY G1 prop_g1_an_exact_call_is_one_definition_or_elsewhere ANCHOR call_targets
    PROPERTY G2 prop_g2_a_candidate_list_is_complete_only_when_flagged_and_fully_located ANCHOR call_targets
    PROPERTY G3 prop_g3_a_call_with_no_named_definition_is_unknown ANCHOR call_targets
    PROPERTY G4 prop_g4_the_located_definition_is_the_smallest_containing_one ANCHOR enclosing_definition
    PROPERTY G5 prop_g5_only_a_definite_answer_is_reported_as_not_send ANCHOR withholds_send *)

(** The candidates of a file are stored in one list, grouped by call in
    call order. Each call records how many are its own. *)
Fixpoint slices {A : Type} (counts : list nat) (rows : list A) : list (list A) :=
  match counts with
  | [] => []
  | count :: rest => firstn count rows :: slices rest (skipn count rows)
  end.

(** G0: when the counts add up to the number of candidates, the slices are
    disjoint, in order, cover every candidate, and each has its call's
    count. *)
Theorem each_call_gets_exactly_its_own_candidates :
  forall (A : Type) (counts : list nat) (rows : list A),
  list_sum counts = length rows ->
  concat (slices counts rows) = rows /\
  map (@length A) (slices counts rows) = counts.
Proof.
  intros A counts. induction counts as [| count rest hypothesis]; intros rows total.
  - simpl in *. destruct rows; [split; reflexivity | discriminate].
  - simpl in total. simpl.
    assert (count <= length rows) as fits by lia.
    assert (list_sum rest = length (skipn count rows)) as remaining
      by (rewrite length_skipn; lia).
    destruct (hypothesis (skipn count rows) remaining) as [covered counted].
    split.
    + rewrite covered. apply firstn_skipn.
    + rewrite counted. f_equal. apply firstn_length_le. exact fits.
Qed.

Definition exact (kind : nat) : bool := (kind =? 1) || (kind =? 2) || (kind =? 3).

Definition open (kind : nat) : bool := (kind =? 4) || (kind =? 5).

Inductive Targets :=
  | One (definition : nat)
  | Elsewhere
  | OneOf (definitions : list nat) (complete : bool)
  | Unknown.

(** [target] is the located node of the reached definition; [located] are
    the located nodes of the [listed] candidates the compiler reported;
    [flagged] is the compiler's claim that the list is every visible
    implementation. *)
Definition call_targets (kind : nat) (target : option nat) (located : list nat)
    (listed : nat) (flagged : bool) : Targets :=
  if exact kind then
    match target with
    | Some definition => One definition
    | None => Elsewhere
    end
  else if open kind then OneOf located (flagged && (length located =? listed))
  else Unknown.

(** G1: an exact call is answered with its one located definition, or with
    "elsewhere" when that definition is not in the graph; never with a
    list and never with "unknown". *)
Theorem an_exact_call_is_one_definition_or_elsewhere :
  forall kind target located listed flagged,
  exact kind = true ->
  call_targets kind target located listed flagged =
    match target with Some definition => One definition | None => Elsewhere end.
Proof.
  intros kind target located listed flagged is_exact. unfold call_targets.
  rewrite is_exact. reflexivity.
Qed.

(** G2: a candidate list is called complete only when the compiler flagged
    it and every listed candidate was located. One candidate missing from
    the graph withholds the claim. *)
Theorem a_candidate_list_is_complete_only_when_flagged_and_fully_located :
  forall kind target located listed flagged definitions,
  call_targets kind target located listed flagged = OneOf definitions true ->
  open kind = true /\ definitions = located /\ flagged = true /\ length located = listed.
Proof.
  intros kind target located listed flagged definitions answer. unfold call_targets in answer.
  destruct (exact kind); [destruct target; discriminate |].
  destruct (open kind); [| discriminate].
  injection answer as same complete. symmetry in same.
  rewrite andb_true_iff, Nat.eqb_eq in complete. tauto.
Qed.

Theorem a_missing_candidate_withholds_completeness :
  forall kind target located listed flagged,
  length located < listed ->
  forall definitions,
  call_targets kind target located listed flagged <> OneOf definitions true.
Proof.
  intros kind target located listed flagged fewer definitions answer.
  apply a_candidate_list_is_complete_only_when_flagged_and_fully_located in answer.
  lia.
Qed.

(** G3: the answer is "unknown" exactly for the kinds for which the
    compiler names no definition and no candidates. *)
Theorem a_call_with_no_named_definition_is_unknown :
  forall kind target located listed flagged,
  call_targets kind target located listed flagged = Unknown <->
  exact kind = false /\ open kind = false.
Proof.
  intros kind target located listed flagged. unfold call_targets.
  destruct (exact kind); [destruct target; split; intro fact;
    try discriminate; destruct fact; discriminate |].
  destruct (open kind); split; intro fact; try discriminate;
    try (destruct fact; discriminate); try (split; reflexivity); reflexivity.
Qed.

(** A definition node with its byte range. *)
Record Definition_ := { node : nat; first : nat; last : nat }.

Definition contains (range_first range_last : nat) (definition : Definition_) : bool :=
  (first definition <=? range_first) && (range_last <=? last definition).

Definition size (definition : Definition_) : nat := last definition - first definition.

Definition smallest_size (definitions : list Definition_) : nat :=
  fold_right (fun definition least => Nat.min (size definition) least)
    (match definitions with [] => 0 | definition :: _ => size definition end)
    definitions.

Lemma smallest_size_is_a_lower_bound : forall definitions definition,
  In definition definitions -> smallest_size definitions <= size definition.
Proof.
  intros definitions definition member. unfold smallest_size.
  generalize (match definitions with [] => 0 | head :: _ => size head end).
  induction definitions as [| head rest hypothesis]; intro start; [contradiction |].
  simpl. destruct member as [same | later].
  - subst. apply Nat.le_min_l.
  - etransitivity; [apply Nat.le_min_r | apply hypothesis; exact later].
Qed.

(** The located definition: the only one of the smallest size among those
    containing the range. *)
Definition enclosing (definitions : list Definition_) (range_first range_last : nat)
  : option Definition_ :=
  let containing := filter (contains range_first range_last) definitions in
  match filter (fun definition => size definition =? smallest_size containing) containing with
  | [only] => Some only
  | _ => None
  end.

(** G4: the located definition contains the range, and every other
    definition containing the range is strictly larger. *)
Theorem the_located_definition_is_the_smallest_containing_one :
  forall definitions range_first range_last found,
  enclosing definitions range_first range_last = Some found ->
  In found definitions /\ contains range_first range_last found = true /\
  forall other, In other definitions -> contains range_first range_last other = true ->
    other <> found -> size found < size other.
Proof.
  intros definitions range_first range_last found located. unfold enclosing in located.
  set (containing := filter (contains range_first range_last) definitions) in *.
  set (least := filter (fun definition => size definition =? smallest_size containing)
                  containing) in *.
  destruct least as [| only [| second rest]] eqn:shape; try discriminate.
  injection located as located. subst only.
  assert (In found least) as in_least by (rewrite shape; left; reflexivity).
  unfold least in in_least. apply filter_In in in_least.
  destruct in_least as [in_containing is_least]. apply Nat.eqb_eq in is_least.
  unfold containing in in_containing. apply filter_In in in_containing.
  destruct in_containing as [member inside].
  split; [exact member | split; [exact inside |]].
  intros other other_member other_inside differs.
  assert (In other containing) as other_containing
    by (unfold containing; apply filter_In; split; assumption).
  pose proof (smallest_size_is_a_lower_bound containing other other_containing) as bound.
  destruct (Nat.eq_dec (size other) (smallest_size containing)) as [equal | unequal].
  - assert (In other least) as other_least.
    { unfold least. apply filter_In. split; [exact other_containing |].
      apply Nat.eqb_eq. exact equal. }
    rewrite shape in other_least. destruct other_least as [same | []].
    exfalso. apply differs. symmetry. exact same.
  - lia.
Qed.

Theorem a_range_inside_no_definition_is_not_located :
  forall definitions range_first range_last,
  (forall definition, In definition definitions ->
     contains range_first range_last definition = false) ->
  enclosing definitions range_first range_last = None.
Proof.
  intros definitions range_first range_last outside. unfold enclosing.
  assert (filter (contains range_first range_last) definitions = []) as none.
  { induction definitions as [| head rest hypothesis]; [reflexivity |].
    simpl. rewrite (outside head (or_introl eq_refl)).
    apply hypothesis. intros definition member. apply outside. right. exact member. }
  rewrite none. reflexivity.
Qed.

(** A type property is 1 (holds), 2 (does not hold) or 3 (undecided). *)
Definition withholds_send (send : nat) : bool := send =? 2.

(** G5: a variable is reported as not Send only on a definite answer. An
    undecided type, or one that is Send, is never reported. *)
Theorem only_a_definite_answer_is_reported_as_not_send : forall send,
  withholds_send send = true <-> send = 2.
Proof. intro send. unfold withholds_send. apply Nat.eqb_eq. Qed.

Theorem an_undecided_type_is_never_reported : withholds_send 3 = false.
Proof. reflexivity. Qed.

Print Assumptions each_call_gets_exactly_its_own_candidates.
Print Assumptions an_exact_call_is_one_definition_or_elsewhere.
Print Assumptions a_candidate_list_is_complete_only_when_flagged_and_fully_located.
Print Assumptions a_missing_candidate_withholds_completeness.
Print Assumptions a_call_with_no_named_definition_is_unknown.
Print Assumptions the_located_definition_is_the_smallest_containing_one.
Print Assumptions a_range_inside_no_definition_is_not_located.
Print Assumptions only_a_definite_answer_is_reported_as_not_send.
Print Assumptions an_undecided_type_is_never_reported.
