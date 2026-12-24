From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** The driver reports each loan with the extent over which it is live.
    This model states which loans are reported, which program points
    count as live, and what the reported extent contains.

    Loan shapes: 1 shared, 2 mutable, 3 two-phase mutable, 4 unique,
    5 fake (a borrow the compiler inserts only to check a match). The wire
    kinds are the shapes 1 to 4. A program point is a number.

    PROPERTY N0 prop_n0_a_loan_is_excluded_exactly_when_it_is_fake_or_not_user_text ANCHOR classify_loan
    PROPERTY N1 prop_n1_every_live_point_is_reached_without_entering_an_ended_point ANCHOR live_points
    PROPERTY N2 prop_n2_every_point_reached_that_way_is_live ANCHOR live_points
    PROPERTY N3 prop_n3_no_ended_point_is_live ANCHOR live_points
    PROPERTY N4 prop_n4_the_live_extent_contains_the_borrow_and_every_live_range ANCHOR live_extent
    PROPERTY N5 prop_n5_a_stored_variable_is_emitted_exactly_when_it_is_new_user_text ANCHOR classify_stored
    PROPERTY N6 prop_n6_every_emitted_loan_row_obeys_the_wire_rules ANCHOR loan_row *)

Definition classify_loan (shape : nat) (span_bounded : bool) : option nat :=
  if span_bounded then
    if (1 <=? shape) && (shape <=? 4) then Some shape else None
  else None.

(** N0: a loan is excluded exactly when it is fake (or of no registered
    shape) or its borrow expression is not user text; an admitted loan
    keeps its shape as its kind. *)
Theorem a_loan_is_excluded_exactly_when_it_is_fake_or_not_user_text :
  forall shape span_bounded,
  classify_loan shape span_bounded = None <->
  span_bounded = false \/ ~ (1 <= shape <= 4).
Proof.
  intros shape span_bounded. unfold classify_loan.
  destruct span_bounded; [| split; [left; reflexivity | reflexivity]].
  destruct ((1 <=? shape) && (shape <=? 4)) eqn:registered.
  - rewrite andb_true_iff, !Nat.leb_le in registered.
    split; [discriminate | intros [absurd | absurd]; [discriminate | lia]].
  - rewrite andb_false_iff, !Nat.leb_gt in registered.
    split; [intros _; right; lia | reflexivity].
Qed.

Theorem an_admitted_loan_keeps_its_shape : forall shape span_bounded kind,
  classify_loan shape span_bounded = Some kind ->
  kind = shape /\ 1 <= kind <= 4 /\ span_bounded = true.
Proof.
  intros shape span_bounded kind admitted. unfold classify_loan in admitted.
  destruct span_bounded; [| discriminate].
  destruct ((1 <=? shape) && (shape <=? 4)) eqn:registered; [| discriminate].
  injection admitted as same. rewrite andb_true_iff, !Nat.leb_le in registered.
  subst kind. repeat split; lia.
Qed.

Section Liveness.

(** [next p] are the points control may reach directly from [p]; [ended p]
    says the borrow checker reports the loan out of scope at [p]. *)
Variable next : nat -> list nat.
Variable ended : nat -> bool.

(** One round: every point reached directly from the frontier that is not
    an ended point. *)
Definition step (frontier : list nat) : list nat :=
  filter (fun point => negb (ended point)) (flat_map next frontier).

(** The points found in at most [rounds] rounds. *)
Fixpoint reach (rounds : nat) (frontier : list nat) : list nat :=
  match rounds with
  | 0 => []
  | S fewer => step frontier ++ reach fewer (step frontier)
  end.

(** A walk of [length] steps from one point to another that enters no
    ended point. *)
Inductive walk : nat -> nat -> nat -> Prop :=
  | walk_one : forall from to,
      In to (next from) -> ended to = false -> walk 1 from to
  | walk_more : forall length from through to,
      In through (next from) -> ended through = false ->
      walk length through to -> walk (S length) from to.

Lemma step_is_one_move : forall frontier point,
  In point (step frontier) <->
  exists from, In from frontier /\ In point (next from) /\ ended point = false.
Proof.
  intros frontier point. unfold step.
  rewrite filter_In, in_flat_map, negb_true_iff. split.
  - intros [[from [member edge]] open]. exists from. tauto.
  - intros [from [member [edge open]]]. split; [exists from; tauto | exact open].
Qed.

(** N1: every point the computation marks live is the end of a walk from
    the borrow that enters no ended point. *)
Theorem every_live_point_is_reached_without_entering_an_ended_point :
  forall rounds frontier point,
  In point (reach rounds frontier) ->
  exists length from, length <= rounds /\ In from frontier /\ walk length from point.
Proof.
  intros rounds. induction rounds as [| fewer hypothesis]; intros frontier point found.
  - contradiction.
  - simpl in found. apply in_app_or in found. destruct found as [direct | later].
    + apply step_is_one_move in direct. destruct direct as [from [member [edge open]]].
      exists 1, from. split; [lia | split; [exact member | apply walk_one; assumption]].
    + destruct (hypothesis _ _ later) as [length [through [bound [reached rest]]]].
      apply step_is_one_move in reached. destruct reached as [from [member [edge open]]].
      exists (S length), from.
      split; [lia | split; [exact member | apply walk_more with through; assumption]].
Qed.

(** N2: every point at the end of such a walk of at most [rounds] steps is
    marked live. With as many rounds as there are points, that is every
    point reachable that way. *)
Theorem every_point_reached_that_way_is_live :
  forall length from point, walk length from point ->
  forall rounds frontier, In from frontier -> length <= rounds ->
  In point (reach rounds frontier).
Proof.
  intros length from point path.
  induction path as [from to edge open | length from through to edge open rest hypothesis];
    intros rounds frontier member bound.
  - destruct rounds as [| fewer]; [lia |]. simpl. apply in_or_app. left.
    apply step_is_one_move. exists from. tauto.
  - destruct rounds as [| fewer]; [lia |]. simpl. apply in_or_app. right.
    apply hypothesis; [| lia]. apply step_is_one_move. exists from. tauto.
Qed.

(** N3: a point at which the loan went out of scope is never live. *)
Theorem no_ended_point_is_live : forall rounds frontier point,
  In point (reach rounds frontier) -> ended point = false.
Proof.
  intros rounds. induction rounds as [| fewer hypothesis]; intros frontier point found.
  - contradiction.
  - simpl in found. apply in_app_or in found. destruct found as [direct | later].
    + apply step_is_one_move in direct. destruct direct as [_ [_ [_ open]]]. exact open.
    + exact (hypothesis _ _ later).
Qed.

End Liveness.

(** The live extent: the smallest range containing the borrow expression
    and every user-written range at which the loan is live. *)
Definition live_extent (borrow : nat * nat) (ranges : list (nat * nat)) : nat * nat :=
  fold_left
    (fun extent range => (Nat.min (fst extent) (fst range), Nat.max (snd extent) (snd range)))
    ranges borrow.

Lemma live_extent_only_grows : forall ranges extent,
  fst (live_extent extent ranges) <= fst extent /\
  snd extent <= snd (live_extent extent ranges).
Proof.
  intros ranges. induction ranges as [| range rest hypothesis]; intro extent.
  - simpl. lia.
  - simpl. destruct (hypothesis (Nat.min (fst extent) (fst range),
      Nat.max (snd extent) (snd range))) as [lower upper].
    simpl in lower, upper. lia.
Qed.

(** N4: the extent contains the borrow expression and every live range. *)
Theorem the_live_extent_contains_the_borrow_and_every_live_range :
  forall ranges borrow,
  (fst (live_extent borrow ranges) <= fst borrow /\
   snd borrow <= snd (live_extent borrow ranges)) /\
  forall range, In range ranges ->
    fst (live_extent borrow ranges) <= fst range /\
    snd range <= snd (live_extent borrow ranges).
Proof.
  intros ranges. induction ranges as [| head rest hypothesis]; intro borrow.
  - split; [simpl; lia | contradiction].
  - split; [apply live_extent_only_grows |].
    intros range member. simpl.
    set (grown := (Nat.min (fst borrow) (fst head), Nat.max (snd borrow) (snd head))).
    destruct member as [same | later].
    + subst range. destruct (live_extent_only_grows rest grown) as [lower upper].
      unfold grown in lower, upper. simpl in lower, upper. unfold grown. lia.
    + destruct (hypothesis grown) as [_ covered]. exact (covered range later).
Qed.

(** The extent is no larger than needed: each bound is the borrow's or a
    live range's. *)
Theorem the_live_extent_is_tight : forall ranges borrow,
  (fst (live_extent borrow ranges) = fst borrow \/
   exists range, In range ranges /\ fst (live_extent borrow ranges) = fst range) /\
  (snd (live_extent borrow ranges) = snd borrow \/
   exists range, In range ranges /\ snd (live_extent borrow ranges) = snd range).
Proof.
  intros ranges. induction ranges as [| head rest hypothesis]; intro borrow.
  - simpl. split; left; reflexivity.
  - simpl. set (grown := (Nat.min (fst borrow) (fst head), Nat.max (snd borrow) (snd head))).
    destruct (hypothesis grown) as [[lower | [range [member lower]]] [upper | [other [found upper]]]];
      unfold grown in lower, upper; simpl in lower, upper; fold grown in lower, upper; split.
    all: try (right; exists range; split; [right; exact member | exact lower]).
    all: try (right; exists other; split; [right; exact found | exact upper]).
    all: try (rewrite lower; destruct (Nat.min_dec (fst borrow) (fst head)) as [pick | pick];
      rewrite pick; [left; reflexivity | right; exists head; split; [left; reflexivity | reflexivity]]).
    all: try (rewrite upper; destruct (Nat.max_dec (snd borrow) (snd head)) as [pick | pick];
      rewrite pick; [left; reflexivity | right; exists head; split; [left; reflexivity | reflexivity]]).
Qed.

Definition classify_stored (suspension_bounded binding_bounded repeated : bool) : bool :=
  suspension_bounded && binding_bounded && negb repeated.

(** N5: a stored variable is emitted exactly when its suspension and its
    binding are user text and it was not already emitted for that
    suspension. *)
Theorem a_stored_variable_is_emitted_exactly_when_it_is_new_user_text :
  forall suspension_bounded binding_bounded repeated,
  classify_stored suspension_bounded binding_bounded repeated = true <->
  suspension_bounded = true /\ binding_bounded = true /\ repeated = false.
Proof.
  intros [] [] []; unfold classify_stored; simpl; split; intro fact;
    try discriminate; try (repeat split; reflexivity); try reflexivity;
    destruct fact as [? [? ?]]; discriminate.
Qed.

(** The row of an admitted loan: its kind, whether it is flagged
    activated, the borrow range and the live extent. *)
Definition loan_row (kind : nat) (activated : bool) (borrow : nat * nat)
    (ranges : list (nat * nat)) : nat * bool * (nat * nat) * (nat * nat) :=
  (kind, activated && (kind =? 3), borrow, live_extent borrow ranges).

(** N6: the row of an admitted loan obeys the wire rules: a registered
    kind, the activated flag only on a two-phase loan, and a live extent
    that contains the borrow expression and stays inside the source when
    the borrow and every live range do. *)
Theorem every_emitted_loan_row_obeys_the_wire_rules :
  forall shape kind activated borrow ranges source_bytes,
  classify_loan shape true = Some kind ->
  fst borrow < snd borrow -> snd borrow <= source_bytes ->
  (forall range, In range ranges -> snd range <= source_bytes) ->
  let '(row_kind, row_activated, _, extent) := loan_row kind activated borrow ranges in
  1 <= row_kind <= 4 /\
  (row_activated = true -> row_kind = 3) /\
  fst extent <= fst borrow /\ snd borrow <= snd extent /\ snd extent <= source_bytes.
Proof.
  intros shape kind activated borrow ranges source_bytes admitted non_empty inside bounded.
  apply an_admitted_loan_keeps_its_shape in admitted. destruct admitted as [_ [registered _]].
  unfold loan_row.
  destruct (the_live_extent_contains_the_borrow_and_every_live_range ranges borrow)
    as [[lower upper] _].
  destruct (the_live_extent_is_tight ranges borrow) as [_ [same | [range [member same]]]].
  - repeat split; try lia.
    intro flagged. rewrite andb_true_iff, Nat.eqb_eq in flagged. tauto.
  - specialize (bounded range member). repeat split; try lia.
    intro flagged. rewrite andb_true_iff, Nat.eqb_eq in flagged. tauto.
Qed.

Print Assumptions a_loan_is_excluded_exactly_when_it_is_fake_or_not_user_text.
Print Assumptions an_admitted_loan_keeps_its_shape.
Print Assumptions every_live_point_is_reached_without_entering_an_ended_point.
Print Assumptions every_point_reached_that_way_is_live.
Print Assumptions no_ended_point_is_live.
Print Assumptions the_live_extent_contains_the_borrow_and_every_live_range.
Print Assumptions the_live_extent_is_tight.
Print Assumptions a_stored_variable_is_emitted_exactly_when_it_is_new_user_text.
Print Assumptions every_emitted_loan_row_obeys_the_wire_rules.
