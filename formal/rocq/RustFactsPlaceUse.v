From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The driver looks at each statement that uses a place through a path or
    borrows a place (a candidate) and either emits a row or excludes it.
    This model states the admission rule and the per-body count.

    Access codes: 0 is an access that is not source-level (a compiler-made
    borrow, a closure capture, a raw pointer); 1 Copy, 2 Move, 3 shared
    borrow, 4 mutable borrow, 5 two-phase mutable borrow.

    PROPERTY U0 prop_u0_classifier_equals_its_rule ANCHOR classify_place_use
    PROPERTY U1 prop_u1_whole_local_transfer_is_never_a_place_use ANCHOR classify_place_use
    PROPERTY U2 prop_u2_unsupported_access_never_emits ANCHOR classify_place_use
    PROPERTY U3 prop_u3_unsupported_or_long_path_never_emits ANCHOR wire_path
    PROPERTY U4 prop_u4_every_candidate_is_emitted_or_excluded ANCHOR count_candidate
    PROPERTY U5 prop_u5_emitted_count_equals_admitted_candidates ANCHOR count_candidate
    PROPERTY U6 prop_u6_an_event_is_emitted_only_for_a_whole_source_variable ANCHOR classify_place_event
    PROPERTY U7 prop_u7_a_capture_is_emitted_only_with_a_mode_and_three_source_ranges ANCHOR classify_capture *)

Record Candidate := {
  access : nat;
  path_supported : bool;
  path_len : nat;
  root_span : bool;
  span_bounded : bool
}.

Definition is_transfer (code : nat) : bool := (code =? 1) || (code =? 2).

Definition classify (candidate : Candidate) : option nat :=
  if (1 <=? access candidate) && (access candidate <=? 5)
     && path_supported candidate
     && (path_len candidate <=? 8)
     && root_span candidate
     && span_bounded candidate
     && negb (is_transfer (access candidate) && (path_len candidate =? 0))
  then Some (access candidate)
  else None.

(** U0: a row is emitted exactly when every condition holds, and it carries
    the candidate's access code. *)
Theorem classifier_equals_its_rule : forall candidate code,
  classify candidate = Some code <->
  code = access candidate /\ 1 <= code <= 5 /\
  path_supported candidate = true /\ path_len candidate <= 8 /\
  root_span candidate = true /\ span_bounded candidate = true /\
  (is_transfer code = true -> path_len candidate <> 0).
Proof.
  intros candidate code. unfold classify.
  destruct ((1 <=? access candidate) && (access candidate <=? 5)
            && path_supported candidate && (path_len candidate <=? 8)
            && root_span candidate && span_bounded candidate
            && negb (is_transfer (access candidate) && (path_len candidate =? 0)))
    eqn:admitted.
  - rewrite !andb_true_iff, negb_true_iff, !Nat.leb_le in admitted.
    destruct admitted as [[[[[[low high] supported] short] root] bounded] has_path].
    split.
    + intro emitted. inversion emitted. subst.
      repeat split; try assumption.
      intros transfer empty. rewrite transfer in has_path. simpl in has_path.
      apply Nat.eqb_neq in has_path. contradiction.
    + intros [same _]. subst. reflexivity.
  - split; [discriminate |].
    intros [same [[low high] [supported [short [root [bounded has_path]]]]]].
    subst. exfalso.
    assert (holds : (1 <=? access candidate) && (access candidate <=? 5)
              && path_supported candidate && (path_len candidate <=? 8)
              && root_span candidate && span_bounded candidate
              && negb (is_transfer (access candidate) && (path_len candidate =? 0)) = true).
    { rewrite !andb_true_iff, negb_true_iff, !Nat.leb_le.
      repeat split; try assumption.
      destruct (is_transfer (access candidate)) eqn:transfer; simpl; [| reflexivity].
      apply Nat.eqb_neq. apply has_path. reflexivity. }
    congruence.
Qed.

(** U1: a Copy or Move of a whole local is never a place-use row. It is a
    site row, so the two profiles never describe one statement twice. *)
Theorem whole_local_transfer_is_never_a_place_use : forall candidate,
  is_transfer (access candidate) = true -> path_len candidate = 0 ->
  classify candidate = None.
Proof.
  intros candidate transfer empty. unfold classify.
  rewrite transfer, empty. simpl. rewrite !andb_false_r. reflexivity.
Qed.

(** U2: an access that is not source-level is never emitted. *)
Theorem unsupported_access_never_emits : forall candidate,
  access candidate = 0 -> classify candidate = None.
Proof.
  intros candidate unsupported. unfold classify. rewrite unsupported. reflexivity.
Qed.

(** U3: an unsupported path step, or a path longer than eight steps, is
    never emitted. *)
Theorem unsupported_or_long_path_never_emits : forall candidate,
  path_supported candidate = false \/ 8 < path_len candidate ->
  classify candidate = None.
Proof.
  intros candidate [unsupported | long]; unfold classify.
  - rewrite unsupported. rewrite andb_false_r. reflexivity.
  - assert (over : path_len candidate <=? 8 = false) by (apply Nat.leb_gt; exact long).
    rewrite over. rewrite !andb_false_r. reflexivity.
Qed.

(** The per-body count: every candidate is visited and is then counted as
    emitted or as excluded. *)
Record Count := { visited : nat; emitted : nat; excluded : nat }.

Definition count_one (count : Count) (candidate : Candidate) : Count :=
  match classify candidate with
  | Some _ => {| visited := S (visited count); emitted := S (emitted count);
                 excluded := excluded count |}
  | None => {| visited := S (visited count); emitted := emitted count;
               excluded := S (excluded count) |}
  end.

Definition count_all (candidates : list Candidate) (start : Count) : Count :=
  fold_left count_one candidates start.

Definition admitted (candidate : Candidate) : bool :=
  match classify candidate with Some _ => true | None => false end.

Lemma count_one_steps : forall count candidate,
  visited (count_one count candidate) = S (visited count) /\
  emitted (count_one count candidate) =
    emitted count + (if admitted candidate then 1 else 0) /\
  excluded (count_one count candidate) =
    excluded count + (if admitted candidate then 0 else 1).
Proof.
  intros count candidate. unfold count_one, admitted.
  destruct (classify candidate) as [code |]; simpl; repeat split; lia.
Qed.

Lemma count_all_from : forall candidates start,
  visited (count_all candidates start) = visited start + length candidates /\
  emitted (count_all candidates start) =
    emitted start + length (filter admitted candidates) /\
  emitted (count_all candidates start) + excluded (count_all candidates start) =
    emitted start + excluded start + length candidates.
Proof.
  induction candidates as [| candidate rest hypothesis]; intro start.
  - unfold count_all. simpl. repeat split; lia.
  - destruct (hypothesis (count_one start candidate))
      as [all_visited [all_emitted all_balanced]].
    destruct (count_one_steps start candidate)
      as [one_visited [one_emitted one_excluded]].
    change (count_all (candidate :: rest) start)
      with (count_all rest (count_one start candidate)).
    (* The balance is rewritten first: it mentions the emitted count, which
       the second equation would otherwise replace. *)
    rewrite all_balanced, all_visited, all_emitted,
      one_visited, one_emitted, one_excluded.
    simpl filter. simpl length.
    destruct (admitted candidate); simpl length; repeat split; lia.
Qed.

Definition zero : Count := {| visited := 0; emitted := 0; excluded := 0 |}.

(** U4: after any scan, visited = emitted + excluded. *)
Theorem every_candidate_is_emitted_or_excluded : forall candidates,
  let count := count_all candidates zero in
  visited count = emitted count + excluded count /\
  visited count = length candidates.
Proof.
  intro candidates. simpl.
  destruct (count_all_from candidates zero) as [all_visited [_ all_balanced]].
  simpl in *. lia.
Qed.

(** U5: the emitted count is the number of admitted candidates. *)
Theorem emitted_count_equals_admitted_candidates : forall candidates,
  emitted (count_all candidates zero) = length (filter admitted candidates).
Proof.
  intro candidates.
  destruct (count_all_from candidates zero) as [_ [all_emitted _]].
  simpl in all_emitted. exact all_emitted.
Qed.

(** ** Storage and drop events

    A storage marker or a drop is a candidate event. It is emitted only for
    a variable written in the source, taken as a whole, whose event span and
    binding both lie in the admitted source text. *)
Record EventCandidate := {
  user_variable : bool;
  whole_local : bool;
  event_span_bounded : bool;
  declaration_bounded : bool
}.

Definition event_admitted (candidate : EventCandidate) : bool :=
  user_variable candidate && whole_local candidate
  && event_span_bounded candidate && declaration_bounded candidate.

(** U6: an emitted event names a whole source variable with both ranges in
    the source; a compiler temporary or a drop of a part is never emitted. *)
Theorem an_event_is_emitted_only_for_a_whole_source_variable : forall candidate,
  event_admitted candidate = true <->
  user_variable candidate = true /\ whole_local candidate = true /\
  event_span_bounded candidate = true /\ declaration_bounded candidate = true.
Proof.
  intro candidate. unfold event_admitted. rewrite !andb_true_iff. tauto.
Qed.

(** ** Captures

    Each variable a closure or async body captures is a candidate. *)
Record CaptureCandidate := {
  mode_supported : bool;
  use_bounded : bool;
  binding_bounded : bool;
  closure_bounded : bool
}.

Definition capture_admitted (candidate : CaptureCandidate) : bool :=
  mode_supported candidate && use_bounded candidate
  && binding_bounded candidate && closure_bounded candidate.

(** U7: an emitted capture has a registered mode, and its use, its binding
    and its closure are all ranges of the admitted source text. *)
Theorem a_capture_is_emitted_only_with_a_mode_and_three_source_ranges :
  forall candidate,
  capture_admitted candidate = true <->
  mode_supported candidate = true /\ use_bounded candidate = true /\
  binding_bounded candidate = true /\ closure_bounded candidate = true.
Proof.
  intro candidate. unfold capture_admitted. rewrite !andb_true_iff. tauto.
Qed.

Print Assumptions a_capture_is_emitted_only_with_a_mode_and_three_source_ranges.
Print Assumptions an_event_is_emitted_only_for_a_whole_source_variable.
Print Assumptions classifier_equals_its_rule.
Print Assumptions whole_local_transfer_is_never_a_place_use.
Print Assumptions unsupported_access_never_emits.
Print Assumptions unsupported_or_long_path_never_emits.
Print Assumptions count_one_steps.
Print Assumptions count_all_from.
Print Assumptions every_candidate_is_emitted_or_excluded.
Print Assumptions emitted_count_equals_admitted_candidates.
