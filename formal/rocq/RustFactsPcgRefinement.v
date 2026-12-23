From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat.
Import ListNotations.

(** The place-capability graph reconstructed from syntax treats a use of a
    place whose type it cannot classify as a move, and records an issue saying
    so. A compiler fact that the use is a copy lets that one move relation be
    removed. This model states exactly what such a refinement may change.

    A relation has a source place, an operation, an operand and a kind (move
    or not). An issue names a (place, operation) pair. [copy_fact operand] is
    true when a compiler Copy fact was matched to that operand; it is false
    for a Move fact, an absent fact, and an unmatched fact.

    PROPERTY P0 prop_p0_refinement_only_removes_relations_and_issues ANCHOR refine_with_copy_facts
    PROPERTY P1 prop_p1_every_removed_relation_is_a_move_with_a_copy_fact ANCHOR refine_with_copy_facts
    PROPERTY P2 prop_p2_without_copy_facts_nothing_changes ANCHOR refine_with_copy_facts
    PROPERTY P3 prop_p3_a_surviving_move_keeps_its_issue ANCHOR refine_with_copy_facts
    PROPERTY P4 prop_p4_borrow_relations_are_never_removed ANCHOR refine_with_copy_facts
    PROPERTY P5 prop_p5_an_issue_is_removed_only_with_its_last_move ANCHOR refine_with_copy_facts *)

Record Relation := {
  source : nat;
  operation : nat;
  operand : nat;
  is_move : bool
}.

Definition Issue : Type := (nat * nat)%type.

Section Refinement.

Variable copy_fact : nat -> bool.

Definition removed (relation : Relation) : bool :=
  is_move relation && copy_fact (operand relation).

Definition refine_relations (relations : list Relation) : list Relation :=
  filter (fun relation => negb (removed relation)) relations.

Definition concerns (issue : Issue) (relation : Relation) : bool :=
  is_move relation &&
  (source relation =? fst issue) && (operation relation =? snd issue).

(** An issue is dropped when some move it concerns was removed and no move it
    concerns survives. *)
Definition issue_dropped (relations : list Relation) (issue : Issue) : bool :=
  existsb (fun relation => concerns issue relation && removed relation) relations &&
  negb (existsb (concerns issue) (refine_relations relations)).

Definition refine_issues (relations : list Relation) (issues : list Issue)
    : list Issue :=
  filter (fun issue => negb (issue_dropped relations issue)) issues.

(** P0: refinement only removes. *)
Theorem refined_relations_are_original_relations : forall relations relation,
  In relation (refine_relations relations) -> In relation relations.
Proof.
  intros relations relation member. apply filter_In in member. tauto.
Qed.

Theorem refined_issues_are_original_issues : forall relations issues issue,
  In issue (refine_issues relations issues) -> In issue issues.
Proof.
  intros relations issues issue member. apply filter_In in member. tauto.
Qed.

(** P1: a relation disappears only if it is a move whose operand carries a
    matched Copy fact. *)
Theorem every_removed_relation_is_a_move_with_a_copy_fact :
  forall relations relation,
  In relation relations -> ~ In relation (refine_relations relations) ->
  is_move relation = true /\ copy_fact (operand relation) = true.
Proof.
  intros relations relation member absent.
  destruct (removed relation) eqn:was_removed.
  - unfold removed in was_removed. apply andb_true_iff in was_removed.
    exact was_removed.
  - exfalso. apply absent. apply filter_In. split; [exact member |].
    rewrite was_removed. reflexivity.
Qed.

(** P4: relations that are not moves (borrows and reborrows) all survive. *)
Theorem borrow_relations_are_never_removed : forall relations relation,
  In relation relations -> is_move relation = false ->
  In relation (refine_relations relations).
Proof.
  intros relations relation member not_move. apply filter_In.
  split; [exact member |]. unfold removed. rewrite not_move. reflexivity.
Qed.

(** P3: a move that survives keeps any issue recorded for it, so a finding
    that was qualified by missing type evidence stays qualified. *)
Theorem a_surviving_move_keeps_its_issue :
  forall relations issues relation,
  In relation (refine_relations relations) -> is_move relation = true ->
  In (source relation, operation relation) issues ->
  In (source relation, operation relation) (refine_issues relations issues).
Proof.
  intros relations issues relation survives moves recorded.
  apply filter_In. split; [exact recorded |].
  unfold issue_dropped.
  assert (still_concerned :
    existsb (concerns (source relation, operation relation))
      (refine_relations relations) = true).
  { apply existsb_exists. exists relation. split; [exact survives |].
    unfold concerns. simpl. rewrite moves, !Nat.eqb_refl. reflexivity. }
  rewrite still_concerned, andb_false_r. reflexivity.
Qed.

(** P5: an issue disappears only when a move it concerns was removed and no
    move it concerns is left. *)
Theorem an_issue_is_removed_only_with_its_last_move :
  forall relations issues issue,
  In issue issues -> ~ In issue (refine_issues relations issues) ->
  (exists relation, In relation relations /\
     concerns issue relation = true /\ removed relation = true) /\
  (forall relation, In relation (refine_relations relations) ->
     concerns issue relation = false).
Proof.
  intros relations issues issue member absent.
  destruct (issue_dropped relations issue) eqn:dropped.
  - unfold issue_dropped in dropped. apply andb_true_iff in dropped.
    destruct dropped as [some_removed none_left]. split.
    + apply existsb_exists in some_removed.
      destruct some_removed as [relation [in_relations both]].
      apply andb_true_iff in both. exists relation. tauto.
    + intros relation survives.
      destruct (concerns issue relation) eqn:concerned; [| reflexivity].
      apply negb_true_iff in none_left.
      assert (found : existsb (concerns issue) (refine_relations relations) = true)
        by (apply existsb_exists; exists relation; split; assumption).
      rewrite found in none_left. discriminate.
  - exfalso. apply absent. apply filter_In. split; [exact member |].
    rewrite dropped. reflexivity.
Qed.

End Refinement.

(** P2: with no matched Copy fact (Move facts, absent facts, unmatched or
    stale facts all count as none) the refinement is the identity. *)
Lemma filter_true_is_identity : forall (Member : Type) (keep : Member -> bool)
    (members : list Member),
  (forall member, In member members -> keep member = true) ->
  filter keep members = members.
Proof.
  intros Member keep members. induction members as [| head rest hypothesis];
    intro all_kept; simpl; [reflexivity |].
  rewrite (all_kept head (or_introl eq_refl)). f_equal.
  apply hypothesis. intros member member_in. apply all_kept. right. exact member_in.
Qed.

Theorem without_copy_facts_relations_are_unchanged : forall relations,
  refine_relations (fun _ => false) relations = relations.
Proof.
  intro relations. apply filter_true_is_identity. intros relation _.
  unfold removed. rewrite andb_false_r. reflexivity.
Qed.

Theorem without_copy_facts_issues_are_unchanged : forall relations issues,
  refine_issues (fun _ => false) relations issues = issues.
Proof.
  intros relations issues. apply filter_true_is_identity. intros issue _.
  unfold issue_dropped.
  assert (none_removed :
    existsb (fun relation => concerns issue relation &&
               removed (fun _ => false) relation) relations = false).
  { induction relations as [| head rest hypothesis]; simpl; [reflexivity |].
    rewrite hypothesis. unfold removed. rewrite !andb_false_r. reflexivity. }
  rewrite none_removed. reflexivity.
Qed.

Print Assumptions refined_relations_are_original_relations.
Print Assumptions refined_issues_are_original_issues.
Print Assumptions every_removed_relation_is_a_move_with_a_copy_fact.
Print Assumptions borrow_relations_are_never_removed.
Print Assumptions a_surviving_move_keeps_its_issue.
Print Assumptions an_issue_is_removed_only_with_its_last_move.
Print Assumptions filter_true_is_identity.
Print Assumptions without_copy_facts_relations_are_unchanged.
Print Assumptions without_copy_facts_issues_are_unchanged.
