From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Compiler storage and drop events are attached to the identifier node of
    the variable they concern. This model states when an event is admitted,
    how the events of one variable are grouped, and what the join attaches.

    Kinds: 1 storage live, 2 storage dead, 3 drop. [cleanup] is 1 when the
    event is reached only while unwinding. A binding is the byte range of
    the variable's name in its declaration.

    PROPERTY L0 prop_l0_admitted_event_is_typed_and_in_source ANCHOR admit_place_event
    PROPERTY L1 prop_l1_each_event_is_grouped_into_exactly_one_list ANCHOR group_event
    PROPERTY L2 prop_l2_a_lifetime_holds_exactly_the_events_of_its_binding ANCHOR join_variable_lifetimes
    PROPERTY L3 prop_l3_events_for_other_source_match_nothing ANCHOR join_variable_lifetimes *)

Record Row := {
  row_body : nat;
  row_kind : nat;
  row_cleanup : nat;
  row_start : nat;
  row_end : nat;
  row_binding_start : nat;
  row_binding_end : nat
}.

Definition admits (bodies source_bytes : nat) (row : Row) : bool :=
  (row_body row <? bodies)
  && (1 <=? row_kind row) && (row_kind row <=? 3)
  && (row_cleanup row <=? 1)
  && (row_start row <? row_end row) && (row_end row <=? source_bytes)
  && (row_binding_start row <? row_binding_end row)
  && (row_binding_end row <=? source_bytes).

(** L0: an admitted event has a registered kind and flag, and both of its
    ranges are non-empty ranges of the source text. *)
Theorem admitted_event_is_typed_and_in_source : forall bodies source_bytes row,
  admits bodies source_bytes row = true <->
  row_body row < bodies /\ 1 <= row_kind row <= 3 /\ row_cleanup row <= 1 /\
  row_start row < row_end row <= source_bytes /\
  row_binding_start row < row_binding_end row <= source_bytes.
Proof.
  intros bodies source_bytes row. unfold admits.
  rewrite !andb_true_iff, !Nat.ltb_lt, !Nat.leb_le. tauto.
Qed.

(** An admitted event: its binding, its kind and whether it is on an unwind
    path. *)
Record Event := { binding : nat; kind : nat; on_unwind : bool }.

(** The four lists of a lifetime: storage live, storage dead, drops on
    ordinary paths, drops while unwinding. *)
Definition list_of (event : Event) : nat :=
  match kind event, on_unwind event with
  | 1, _ => 0
  | 2, _ => 1
  | _, false => 2
  | _, true => 3
  end.

Definition in_list (target : nat) (events : list Event) : list Event :=
  filter (fun event => list_of event =? target) events.

Lemma list_of_is_below_four : forall event, list_of event < 4.
Proof.
  intros [bound [| [| [| more]]] [|]]; unfold list_of; simpl; lia.
Qed.

(** L1: the four lists partition the events: their sizes add up to the
    number of events, so each event is in exactly one list. *)
Theorem each_event_is_grouped_into_exactly_one_list : forall events,
  length (in_list 0 events) + length (in_list 1 events)
  + length (in_list 2 events) + length (in_list 3 events) = length events.
Proof.
  induction events as [| event rest hypothesis]; [reflexivity |].
  unfold in_list in *. simpl.
  pose proof (list_of_is_below_four event) as bound.
  destruct (list_of event) as [| [| [| [| more]]]]; simpl; lia.
Qed.

Theorem a_drop_is_never_listed_as_storage : forall event,
  kind event = 3 -> list_of event = 2 \/ list_of event = 3.
Proof.
  intros [bound sort unwind] is_drop. simpl in is_drop. subst.
  unfold list_of. simpl. destruct unwind; [right | left]; reflexivity.
Qed.

(** The join attaches to a declaration the events whose binding is that
    declaration's byte range. *)
Definition attached (declaration : nat) (events : list Event) : list Event :=
  filter (fun event => binding event =? declaration) events.

(** L2: a lifetime holds exactly the events of its binding: every attached
    event has that binding, and every event with that binding is attached. *)
Theorem a_lifetime_holds_exactly_the_events_of_its_binding :
  forall declaration events event,
  In event (attached declaration events) <->
  In event events /\ binding event = declaration.
Proof.
  intros declaration events event. unfold attached.
  rewrite filter_In, Nat.eqb_eq. tauto.
Qed.

Theorem lifetimes_of_different_bindings_share_no_event :
  forall first second events event,
  first <> second ->
  In event (attached first events) -> ~ In event (attached second events).
Proof.
  intros first second events event differ in_first in_second.
  apply a_lifetime_holds_exactly_the_events_of_its_binding in in_first.
  apply a_lifetime_holds_exactly_the_events_of_its_binding in in_second.
  destruct in_first as [_ is_first]. destruct in_second as [_ is_second]. congruence.
Qed.

(** The join runs only when the facts describe the text the graph was built
    from. *)
Definition joined (describes : bool) (declaration : nat) (events : list Event)
    (event : Event) : Prop :=
  describes = true /\ In event (attached declaration events).

(** L3: events for other text are attached to nothing. *)
Theorem events_for_other_source_match_nothing : forall declaration events event,
  ~ joined false declaration events event.
Proof.
  intros declaration events event [describes _]. discriminate.
Qed.

Print Assumptions admitted_event_is_typed_and_in_source.
Print Assumptions list_of_is_below_four.
Print Assumptions each_event_is_grouped_into_exactly_one_list.
Print Assumptions a_drop_is_never_listed_as_storage.
Print Assumptions a_lifetime_holds_exactly_the_events_of_its_binding.
Print Assumptions lifetimes_of_different_bindings_share_no_event.
Print Assumptions events_for_other_source_match_nothing.
