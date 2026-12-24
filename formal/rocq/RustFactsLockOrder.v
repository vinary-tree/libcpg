From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Lock order from compiler facts. The consumer admits lock rows, joins
    them to graph nodes, computes for each acquisition the interval over
    which its lock is held, and orders the acquire, release and call steps
    of each function for the lock-order solver. This model states the
    rules of each of those decisions.

    PROPERTY O0 prop_o0_an_acquisition_is_admitted_exactly_when_the_wire_accepts_it ANCHOR admit_lock
    PROPERTY O1 prop_o1_a_hold_ends_at_the_first_move_or_else_the_last_drop ANCHOR hold_end
    PROPERTY O2 prop_o2_every_acquire_precedes_its_own_release ANCHOR ordered_steps
    PROPERTY O3 prop_o3_a_lock_released_where_another_is_acquired_is_not_held_with_it ANCHOR ordered_steps
    PROPERTY O4 prop_o4_only_a_lock_that_is_a_node_of_the_graph_is_ordered ANCHOR hold_of
    PROPERTY O5 prop_o5_a_guard_is_held_at_a_suspension_only_when_stored_inside_its_hold ANCHOR guard_is_held_at
    PROPERTY O6 prop_o6_facts_of_another_compilation_are_refused ANCHOR lock_evidence_from_facts *)

(** A decoded row. A resource hash of 0 names nothing; the pair 0, 0
    stands for "no range". *)
Record Row := {
  body : nat;
  mode : nat;
  primitive : nat;
  resource_kind : nat;
  resource : nat;
  call_start : nat;
  call_end : nat;
  resource_start : nat;
  resource_end : nat;
  guard_start : nat;
  guard_end : nat
}.

Definition optional_range (source_bytes first last : nat) : bool :=
  ((first =? 0) && (last =? 0)) || ((first <? last) && (last <=? source_bytes)).

(** The wire's per-row rule, as in [RustFactsLockWire]. *)
Definition valid (bodies source_bytes : nat) (row : Row) : bool :=
  (body row <? bodies)
  && (((primitive row =? 1) && (mode row =? 1))
      || ((primitive row =? 2) && ((mode row =? 1) || (mode row =? 2))))
  && ((((resource_kind row =? 1) || (resource_kind row =? 2))
        && negb (resource row =? 0)
        && optional_range source_bytes (resource_start row) (resource_end row))
      || ((resource_kind row =? 3)
        && (resource row =? 0) && (resource_start row =? 0) && (resource_end row =? 0)))
  && (call_start row <? call_end row)
  && (call_end row <=? source_bytes)
  && optional_range source_bytes (guard_start row) (guard_end row).

(** The consumer's admission, in the order the consumer decides it: the
    primitive and mode pair, the declaration range, the lock's kind
    against its name and range, the call range, the guard range, the
    body. *)
Definition admitted (bodies source_bytes : nat) (row : Row) : bool :=
  let named := negb (resource row =? 0) in
  let no_declaration := (resource_start row =? 0) && (resource_end row =? 0) in
  match primitive row, mode row with
  | 1, 1 | 2, 1 | 2, 2 =>
      optional_range source_bytes (resource_start row) (resource_end row)
      && match resource_kind row with
         | 1 | 2 => named
         | 3 => negb named && no_declaration
         | _ => false
         end
      && (call_start row <? call_end row) && (call_end row <=? source_bytes)
      && optional_range source_bytes (guard_start row) (guard_end row)
      && (body row <? bodies)
  | _, _ => false
  end.

(** O0: the consumer admits exactly the rows the wire accepts. *)
Theorem an_acquisition_is_admitted_exactly_when_the_wire_accepts_it :
  forall bodies source_bytes row,
  admitted bodies source_bytes row = valid bodies source_bytes row.
Proof.
  intros bodies source_bytes row. unfold admitted, valid, optional_range.
  generalize (body row <? bodies) (call_start row <? call_end row)
    (call_end row <=? source_bytes)
    (((guard_start row =? 0) && (guard_end row =? 0))
       || ((guard_start row <? guard_end row) && (guard_end row <=? source_bytes)))
    (resource row =? 0) (resource_start row =? 0) (resource_end row =? 0)
    ((resource_start row <? resource_end row) && (resource_end row <=? source_bytes)).
  intros in_file non_empty in_source held unnamed first_zero last_zero declared.
  destruct (primitive row) as [| [| [| other]]]; destruct (mode row) as [| [| [| more]]];
    destruct (resource_kind row) as [| [| [| [| unknown]]]]; simpl;
    destruct in_file, non_empty, in_source, held, unnamed, first_zero, last_zero, declared;
    reflexivity.
Qed.

(** The earliest position at or after [acquired]. *)
Fixpoint first_from (acquired : nat) (positions : list nat) : option nat :=
  match positions with
  | [] => None
  | position :: rest =>
      let later := first_from acquired rest in
      if acquired <=? position then
        match later with
        | Some other => Some (Nat.min position other)
        | None => Some position
        end
      else later
  end.

(** The latest position at or after [acquired]. *)
Fixpoint last_from (acquired : nat) (positions : list nat) : option nat :=
  match positions with
  | [] => None
  | position :: rest =>
      let later := last_from acquired rest in
      if acquired <=? position then
        match later with
        | Some other => Some (Nat.max position other)
        | None => Some position
        end
      else later
  end.

Definition hold_end (acquired : nat) (moves drops : list nat) : option nat :=
  match first_from acquired moves with
  | Some position => Some position
  | None => last_from acquired drops
  end.

Lemma first_from_is_the_earliest : forall acquired positions found,
  first_from acquired positions = Some found ->
  acquired <= found /\ In found positions /\
  forall position, In position positions -> acquired <= position -> found <= position.
Proof.
  intros acquired positions. induction positions as [| head rest hypothesis]; intros found result;
    [discriminate |].
  simpl in result. destruct (acquired <=? head) eqn:counts.
  - apply Nat.leb_le in counts.
    destruct (first_from acquired rest) as [other |] eqn:later.
    + injection result as <-. destruct (hypothesis other eq_refl) as (above & member & least).
      split; [lia | split].
      * destruct (Nat.min_spec head other) as [[_ ->] | [_ ->]]; [left; reflexivity | right; exact member].
      * intros position [<- | inside] bound; [lia |]. specialize (least position inside bound). lia.
    + injection result as <-. split; [exact counts | split; [left; reflexivity |]].
      intros position [<- | inside] bound; [lia |].
      exfalso. clear hypothesis. induction rest as [| next others inner]; [exact inside |].
      simpl in later. destruct (acquired <=? next) eqn:next_counts.
      * destruct (first_from acquired others); discriminate.
      * apply Nat.leb_gt in next_counts. destruct inside as [<- | deeper]; [lia |].
        exact (inner later deeper).
  - apply Nat.leb_gt in counts.
    destruct (hypothesis found result) as (above & member & least).
    split; [exact above | split; [right; exact member |]].
    intros position [<- | inside] bound; [lia | exact (least position inside bound)].
Qed.

Lemma first_from_finds_nothing_only_below : forall acquired positions,
  first_from acquired positions = None ->
  forall position, In position positions -> position < acquired.
Proof.
  intros acquired positions. induction positions as [| head rest hypothesis]; intros result position inside;
    [contradiction |].
  simpl in result. destruct (acquired <=? head) eqn:counts.
  - destruct (first_from acquired rest); discriminate.
  - apply Nat.leb_gt in counts. destruct inside as [<- | deeper]; [exact counts |].
    exact (hypothesis result position deeper).
Qed.

Lemma last_from_is_the_latest : forall acquired positions found,
  last_from acquired positions = Some found ->
  acquired <= found /\ In found positions /\
  forall position, In position positions -> acquired <= position -> position <= found.
Proof.
  intros acquired positions. induction positions as [| head rest hypothesis]; intros found result;
    [discriminate |].
  simpl in result. destruct (acquired <=? head) eqn:counts.
  - apply Nat.leb_le in counts.
    destruct (last_from acquired rest) as [other |] eqn:later.
    + injection result as <-. destruct (hypothesis other eq_refl) as (above & member & greatest).
      split; [lia | split].
      * destruct (Nat.max_spec head other) as [[_ ->] | [_ ->]]; [right; exact member | left; reflexivity].
      * intros position [<- | inside] bound; [lia |]. specialize (greatest position inside bound). lia.
    + injection result as <-. split; [exact counts | split; [left; reflexivity |]].
      intros position [<- | inside] bound; [lia |].
      exfalso. clear hypothesis. induction rest as [| next others inner]; [exact inside |].
      simpl in later. destruct (acquired <=? next) eqn:next_counts.
      * destruct (last_from acquired others); discriminate.
      * apply Nat.leb_gt in next_counts. destruct inside as [<- | deeper]; [lia |].
        exact (inner later deeper).
  - apply Nat.leb_gt in counts.
    destruct (hypothesis found result) as (above & member & greatest).
    split; [exact above | split; [right; exact member |]].
    intros position [<- | inside] bound; [lia | exact (greatest position inside bound)].
Qed.

(** O1: a hold ends at or after the acquisition. It ends at the earliest
    move of the guard that is not before the acquisition; when there is
    no such move, at the latest such drop. *)
Theorem a_hold_ends_at_the_first_move_or_else_the_last_drop :
  forall acquired moves drops released,
  hold_end acquired moves drops = Some released ->
  acquired <= released /\
  ((In released moves /\
      forall position, In position moves -> acquired <= position -> released <= position)
   \/ ((forall position, In position moves -> position < acquired) /\
       In released drops /\
       forall position, In position drops -> acquired <= position -> position <= released)).
Proof.
  intros acquired moves drops released result. unfold hold_end in result.
  destruct (first_from acquired moves) as [position |] eqn:moved.
  - injection result as <-.
    destruct (first_from_is_the_earliest acquired moves position moved) as (above & member & least).
    split; [exact above | left; split; assumption].
  - destruct (last_from_is_the_latest acquired drops released result) as (above & member & greatest).
    split; [exact above | right]. split; [| split; assumption].
    exact (first_from_finds_nothing_only_below acquired moves moved).
Qed.

(** A guard with a move or a drop after the acquisition has a hold end. *)
Theorem a_recorded_guard_has_a_hold_end : forall acquired moves drops position,
  In position moves \/ In position drops ->
  acquired <= position ->
  hold_end acquired moves drops <> None.
Proof.
  intros acquired moves drops position recorded bound. unfold hold_end.
  destruct (first_from acquired moves) as [found |] eqn:moved; [discriminate |].
  destruct recorded as [inside | inside].
  - pose proof (first_from_finds_nothing_only_below acquired moves moved position inside). lia.
  - clear moved. induction drops as [| head rest hypothesis]; [contradiction |].
    simpl. destruct (acquired <=? head) eqn:counts.
    + destruct (last_from acquired rest); discriminate.
    + apply Nat.leb_gt in counts. destruct inside as [<- | deeper]; [lia | exact (hypothesis deeper)].
Qed.

(** Steps are sorted by a key: position, then rank, then the order the
    holds were given in. *)
Definition key := (nat * nat * nat)%type.

Definition before (first second : key) : Prop :=
  let '(first_position, first_rank, first_index) := first in
  let '(second_position, second_rank, second_index) := second in
  first_position < second_position \/
  (first_position = second_position /\
     (first_rank < second_rank \/ (first_rank = second_rank /\ first_index < second_index))).

Definition acquire_key (acquired index : nat) : key := (acquired, 1, index).

Definition release_key (acquired released index : nat) : key :=
  let position := Nat.max released acquired in
  (position, if position =? acquired then 2 else 0, index).

(** O2: the acquire of a hold sorts before its own release, whatever the
    recorded release position is. *)
Theorem every_acquire_precedes_its_own_release : forall acquired released index,
  before (acquire_key acquired index) (release_key acquired released index).
Proof.
  intros acquired released index. unfold before, acquire_key, release_key.
  destruct (Nat.max released acquired =? acquired) eqn:same.
  - apply Nat.eqb_eq in same. right. split; [symmetry; exact same | left; lia].
  - apply Nat.eqb_neq in same. left. lia.
Qed.

(** O3: a lock held over a non-empty interval and released at the position
    where another is acquired is released first, so the two are never
    held together. *)
Theorem a_lock_released_where_another_is_acquired_is_not_held_with_it :
  forall acquired released first_index second_index,
  acquired < released ->
  before (release_key acquired released first_index) (acquire_key released second_index).
Proof.
  intros acquired released first_index second_index non_empty.
  unfold before, acquire_key, release_key.
  replace (Nat.max released acquired) with released by lia.
  replace (released =? acquired) with false by (symmetry; apply Nat.eqb_neq; lia).
  right. split; [reflexivity | left; lia].
Qed.

Inductive NotOrdered := UntracedLock | LockDeclaredElsewhere.

(** What an attached acquisition contributes: its lock's node, or the
    reason it has none. *)
Definition hold_of (lock_node : option nat) (traced : bool) : nat + NotOrdered :=
  match lock_node, traced with
  | Some node, _ => inl node
  | None, true => inr LockDeclaredElsewhere
  | None, false => inr UntracedLock
  end.

(** O4: an acquisition is ordered exactly when its lock is a node of the
    graph, and then under that node. No identity is made up for a lock
    the compiler did not name or the graph does not contain. *)
Theorem only_a_lock_that_is_a_node_of_the_graph_is_ordered : forall lock_node traced node,
  hold_of lock_node traced = inl node <-> lock_node = Some node.
Proof.
  intros [found |] traced node; simpl.
  - split; intro same; injection same as <-; reflexivity.
  - destruct traced; split; discriminate.
Qed.

Theorem a_lock_without_a_node_says_why : forall traced,
  hold_of None traced = inr (if traced then LockDeclaredElsewhere else UntracedLock).
Proof. intros []; reflexivity. Qed.

Definition guard_is_held_at (stored : bool) (acquired released suspension : nat) : bool :=
  stored && (acquired <=? suspension) && (suspension <? released).

(** O5: a guard is reported held at a suspension exactly when the compiler
    stores its variable there and the suspension lies inside the hold. *)
Theorem a_guard_is_held_at_a_suspension_only_when_stored_inside_its_hold :
  forall stored acquired released suspension,
  guard_is_held_at stored acquired released suspension = true <->
  stored = true /\ acquired <= suspension < released.
Proof.
  intros stored acquired released suspension. unfold guard_is_held_at.
  rewrite !andb_true_iff, Nat.leb_le, Nat.ltb_lt. tauto.
Qed.

(** O6: evidence is built only from joins of the compilation the graph's
    source text belongs to; from any other, nothing is built. *)
Definition build {evidence : Type} (same_source same_lock_join same_call_join : bool)
    (steps : evidence) : option evidence :=
  if same_source && same_lock_join && same_call_join then Some steps else None.

Theorem facts_of_another_compilation_are_refused :
  forall (evidence : Type) (steps : evidence) same_source same_lock_join same_call_join,
  build same_source same_lock_join same_call_join steps = Some steps <->
  same_source = true /\ same_lock_join = true /\ same_call_join = true.
Proof.
  intros evidence steps [] [] []; unfold build; simpl; split;
    try (intros (first & second & third)); try discriminate; intuition.
Qed.

Print Assumptions an_acquisition_is_admitted_exactly_when_the_wire_accepts_it.
Print Assumptions a_hold_ends_at_the_first_move_or_else_the_last_drop.
Print Assumptions a_recorded_guard_has_a_hold_end.
Print Assumptions every_acquire_precedes_its_own_release.
Print Assumptions a_lock_released_where_another_is_acquired_is_not_held_with_it.
Print Assumptions only_a_lock_that_is_a_node_of_the_graph_is_ordered.
Print Assumptions a_lock_without_a_node_says_why.
Print Assumptions a_guard_is_held_at_a_suspension_only_when_stored_inside_its_hold.
Print Assumptions facts_of_another_compilation_are_refused.
