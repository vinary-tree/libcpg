From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Place-event rows record where a variable's storage begins and ends and
    where it is dropped. They travel as two more frame kinds of a minor-1
    place-use file. This model states when a set of event rows is accepted.

    Kinds: 1 storage live, 2 storage dead, 3 drop. [cleanup] is 1 when the
    event is in a block reached only while unwinding.

    PROPERTY E0 prop_e0_decoding_returns_exactly_the_encoded_events ANCHOR decode
    PROPERTY E1 prop_e1_an_event_is_accepted_exactly_when_it_is_valid ANCHOR validate_event
    PROPERTY E2 prop_e2_two_events_with_one_key_are_refused ANCHOR check_events_closed
    PROPERTY E3 prop_e3_an_event_ledger_that_does_not_close_is_refused ANCHOR check_events_closed
    PROPERTY E4 prop_e4_a_use_file_is_not_an_event_file_and_conversely ANCHOR decode *)

Record Event := {
  body : nat;
  block : nat;
  position : nat;
  kind : nat;
  cleanup : nat;
  start_byte : nat;
  end_byte : nat;
  declaration_start : nat;
  declaration_end : nat
}.

(** The frame stores the fields in this order. *)
Definition fields (event : Event) : list nat :=
  [body event; block event; position event; kind event; cleanup event;
   start_byte event; end_byte event; declaration_start event; declaration_end event].

Definition of_fields (values : list nat) : option Event :=
  match values with
  | [a; b; c; d; e; f; g; h; i] => Some (Build_Event a b c d e f g h i)
  | _ => None
  end.

(** E0: reading back a written event returns the event. *)
Theorem reading_a_written_event_returns_it : forall event,
  of_fields (fields event) = Some event.
Proof. intros []. reflexivity. Qed.

Definition valid (bodies source_bytes : nat) (event : Event) : bool :=
  (body event <? bodies)
  && (1 <=? kind event) && (kind event <=? 3)
  && (cleanup event <=? 1)
  && (start_byte event <? end_byte event) && (end_byte event <=? source_bytes)
  && (declaration_start event <? declaration_end event)
  && (declaration_end event <=? source_bytes).

(** E1: an event is accepted exactly when it names a body of the file, has
    a registered kind and flag, and both of its ranges lie in the source. *)
Theorem an_event_is_accepted_exactly_when_it_is_valid :
  forall bodies source_bytes event,
  valid bodies source_bytes event = true <->
  body event < bodies /\ 1 <= kind event <= 3 /\ cleanup event <= 1 /\
  start_byte event < end_byte event <= source_bytes /\
  declaration_start event < declaration_end event <= source_bytes.
Proof.
  intros bodies source_bytes event. unfold valid.
  rewrite !andb_true_iff, !Nat.ltb_lt, !Nat.leb_le. tauto.
Qed.

Definition key (event : Event) : nat * nat * nat :=
  (body event, block event, position event).

(** The set of events is accepted when their keys are pairwise distinct. *)
Definition distinct_keys (events : list Event) : Prop := NoDup (map key events).

(** E2: two different positions of an accepted list never share a key. *)
Theorem two_events_with_one_key_are_refused : forall before first middle second after,
  key first = key second ->
  ~ distinct_keys (before ++ first :: middle ++ second :: after).
Proof.
  intros before first middle second after same accepted.
  unfold distinct_keys in accepted.
  rewrite map_app in accepted. simpl in accepted.
  apply NoDup_remove_2 in accepted.
  apply accepted. rewrite map_app. simpl.
  apply in_or_app. right. apply in_or_app. right. left. symmetry. exact same.
Qed.

Record Ledger := { visited : nat; emitted : nat; excluded : nat }.

Definition rows_of (target : nat) (events : list Event) : nat :=
  length (filter (fun event => body event =? target) events).

Definition closes (target : nat) (events : list Event) (ledger : Ledger) : bool :=
  (visited ledger =? emitted ledger + excluded ledger)
  && (emitted ledger =? rows_of target events).

(** E3: a closing ledger accounts for every candidate of its body: each was
    emitted as a row or counted as excluded. *)
Theorem a_closing_ledger_accounts_for_every_candidate : forall target events ledger,
  closes target events ledger = true ->
  visited ledger = rows_of target events + excluded ledger.
Proof.
  intros target events ledger closed. unfold closes in closed.
  rewrite andb_true_iff, !Nat.eqb_eq in closed. lia.
Qed.

Theorem a_ledger_that_does_not_close_is_refused : forall target events ledger,
  visited ledger <> rows_of target events + excluded ledger ->
  closes target events ledger = false.
Proof.
  intros target events ledger differs.
  destruct (closes target events ledger) eqn:closed; [| reflexivity].
  apply a_closing_ledger_accounts_for_every_candidate in closed. contradiction.
Qed.

(** Frame tags: 1 place use, 2 use ledger, 3 place event, 4 event ledger.
    A place-use file carries only the first two; an event file carries one
    event ledger per body. *)
Definition use_file (tags : list nat) : bool :=
  forallb (fun tag => (tag =? 1) || (tag =? 2)) tags.

Definition event_file (bodies : nat) (tags : list nat) : bool :=
  forallb (fun tag => (1 <=? tag) && (tag <=? 4)) tags
  && (count_occ Nat.eq_dec tags 4 =? bodies).

Lemma a_use_file_has_no_event_ledger : forall tags,
  use_file tags = true -> count_occ Nat.eq_dec tags 4 = 0.
Proof.
  induction tags as [| tag rest hypothesis]; intro accepted; [reflexivity |].
  simpl in accepted. rewrite andb_true_iff in accepted.
  destruct accepted as [first others]. simpl.
  destruct (Nat.eq_dec tag 4) as [is_four | not_four].
  - subst. discriminate.
  - exact (hypothesis others).
Qed.

(** E4: with at least one body, no frame list is both a place-use file and
    an event file. *)
Theorem a_use_file_is_not_an_event_file_and_conversely : forall bodies tags,
  0 < bodies -> use_file tags = true -> event_file bodies tags = false.
Proof.
  intros bodies tags some_body accepted. unfold event_file.
  rewrite (a_use_file_has_no_event_ledger tags accepted).
  destruct bodies; [lia |]. simpl. apply andb_false_r.
Qed.

Print Assumptions reading_a_written_event_returns_it.
Print Assumptions an_event_is_accepted_exactly_when_it_is_valid.
Print Assumptions two_events_with_one_key_are_refused.
Print Assumptions a_closing_ledger_accounts_for_every_candidate.
Print Assumptions a_ledger_that_does_not_close_is_refused.
Print Assumptions a_use_file_has_no_event_ledger.
Print Assumptions a_use_file_is_not_an_event_file_and_conversely.
