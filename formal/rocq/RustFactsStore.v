From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** A fact store indexes accepted compiler facts by the text they were
    compiled from. One text can have several compilations, so an entry is a
    pair: the digest of the compiled text and the digest of the fact bytes.
    This model states what insertion and lookup mean.

    PROPERTY S0 prop_s0_lookup_returns_only_units_of_the_queried_source ANCHOR lookup
    PROPERTY S1 prop_s1_lookup_returns_every_inserted_unit ANCHOR lookup
    PROPERTY S2 prop_s2_inserting_twice_changes_nothing ANCHOR insert
    PROPERTY S3 prop_s3_lookup_ignores_insertion_order ANCHOR lookup
    PROPERTY S4 prop_s4_unknown_source_has_no_facts ANCHOR lookup
    PROPERTY S5 prop_s5_stored_units_are_distinct ANCHOR insert *)

Definition Entry : Type := (nat * nat)%type.

Definition same_entry (left right : Entry) : bool :=
  (fst left =? fst right) && (snd left =? snd right).

Lemma same_entry_true : forall left right,
  same_entry left right = true <-> left = right.
Proof.
  intros [left_source left_wire] [right_source right_wire].
  unfold same_entry. simpl. rewrite andb_true_iff, !Nat.eqb_eq.
  split.
  - intros [source wire]. subst. reflexivity.
  - intro same. inversion same. split; reflexivity.
Qed.

Definition stored (entry : Entry) (store : list Entry) : bool :=
  existsb (same_entry entry) store.

Lemma stored_true : forall entry store,
  stored entry store = true <-> In entry store.
Proof.
  intros entry store. unfold stored. rewrite existsb_exists. split.
  - intros [other [member same]]. apply same_entry_true in same. subst. exact member.
  - intro member. exists entry. split; [exact member | apply same_entry_true; reflexivity].
Qed.

Definition insert (entry : Entry) (store : list Entry) : list Entry :=
  if stored entry store then store else entry :: store.

Definition lookup (source : nat) (store : list Entry) : list Entry :=
  filter (fun entry => fst entry =? source) store.

Fixpoint insert_all (entries store : list Entry) : list Entry :=
  match entries with
  | [] => store
  | entry :: rest => insert_all rest (insert entry store)
  end.

Lemma in_insert : forall entry other store,
  In other (insert entry store) <-> other = entry \/ In other store.
Proof.
  intros entry other store. unfold insert.
  destruct (stored entry store) eqn:present.
  - apply stored_true in present. split.
    + intro member. right. exact member.
    + intros [same | member]; [subst; exact present | exact member].
  - simpl. split; intros [same | member]; auto.
Qed.

(** S0: a lookup returns only entries of the queried text. *)
Theorem lookup_returns_only_the_queried_source : forall source store entry,
  In entry (lookup source store) -> fst entry = source.
Proof.
  intros source store entry member. unfold lookup in member.
  apply filter_In in member. destruct member as [_ same].
  apply Nat.eqb_eq. exact same.
Qed.

Lemma in_insert_all : forall entries store other,
  In other (insert_all entries store) <-> In other entries \/ In other store.
Proof.
  induction entries as [| entry rest hypothesis]; intros store other; simpl.
  - split; [intro member; right; exact member | intros [[] | member]; exact member].
  - rewrite hypothesis, in_insert. split.
    + intros [in_rest | [same | in_store]]; auto.
    + intros [[same | in_rest] | in_store]; auto.
Qed.

(** S1: a lookup returns every inserted entry of the queried text. *)
Theorem lookup_returns_every_inserted_unit : forall entries entry,
  In entry entries ->
  In entry (lookup (fst entry) (insert_all entries [])).
Proof.
  intros entries entry member. unfold lookup. apply filter_In. split.
  - apply in_insert_all. left. exact member.
  - apply Nat.eqb_refl.
Qed.

(** S2: inserting an entry that is present changes nothing. *)
Theorem inserting_twice_changes_nothing : forall entry store,
  insert entry (insert entry store) = insert entry store.
Proof.
  intros entry store. unfold insert at 1.
  assert (present : stored entry (insert entry store) = true).
  { apply stored_true. apply in_insert. left. reflexivity. }
  rewrite present. reflexivity.
Qed.

(** S3: which entries a lookup returns does not depend on insertion order. *)
Theorem lookup_ignores_insertion_order : forall first second source entry,
  (forall other, In other first <-> In other second) ->
  In entry (lookup source (insert_all first [])) <->
  In entry (lookup source (insert_all second [])).
Proof.
  intros first second source entry same. unfold lookup.
  rewrite !filter_In, !in_insert_all, same. reflexivity.
Qed.

(** S4: a text with no inserted entry has no facts. *)
Theorem unknown_source_has_no_facts : forall entries source,
  (forall entry, In entry entries -> fst entry <> source) ->
  lookup source (insert_all entries []) = [].
Proof.
  intros entries source absent.
  destruct (lookup source (insert_all entries [])) as [| entry rest] eqn:found;
    [reflexivity |].
  assert (member : In entry (lookup source (insert_all entries [])))
    by (rewrite found; left; reflexivity).
  pose proof (lookup_returns_only_the_queried_source _ _ _ member) as matches.
  unfold lookup in member. apply filter_In in member. destruct member as [inserted _].
  apply in_insert_all in inserted. destruct inserted as [inserted | []].
  exfalso. exact (absent entry inserted matches).
Qed.

(** S5: the store never holds the same entry twice. *)
Lemma insert_keeps_entries_distinct : forall entry store,
  NoDup store -> NoDup (insert entry store).
Proof.
  intros entry store distinct. unfold insert.
  destruct (stored entry store) eqn:present; [exact distinct |].
  constructor; [| exact distinct].
  intro member. apply stored_true in member. congruence.
Qed.

Theorem stored_units_are_distinct : forall entries store,
  NoDup store -> NoDup (insert_all entries store).
Proof.
  induction entries as [| entry rest hypothesis]; intros store distinct; simpl.
  - exact distinct.
  - apply hypothesis. apply insert_keeps_entries_distinct. exact distinct.
Qed.

Print Assumptions same_entry_true.
Print Assumptions stored_true.
Print Assumptions in_insert.
Print Assumptions lookup_returns_only_the_queried_source.
Print Assumptions in_insert_all.
Print Assumptions lookup_returns_every_inserted_unit.
Print Assumptions inserting_twice_changes_nothing.
Print Assumptions lookup_ignores_insertion_order.
Print Assumptions unknown_source_has_no_facts.
Print Assumptions insert_keeps_entries_distinct.
Print Assumptions stored_units_are_distinct.
