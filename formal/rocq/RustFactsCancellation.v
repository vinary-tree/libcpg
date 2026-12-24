From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** What a cancellation at an await drops. The compiler lists, per
    suspension, the variables the suspended state stores, and says for
    each variable and body whether its type needs drop. A stored variable
    is listed for a suspension when it has a type fact in the body that
    suspends there whose type needs, or may need, drop.

    Suspensions, variables, bodies and facts are numbers. [kept] lists
    (suspension, variable) for every stored variable; [types] lists
    (variable, body, answer); [body_of] gives the body of a suspension.

    PROPERTY Y0 prop_y0_every_row_has_a_stored_fact_and_a_type_fact_in_the_suspending_body ANCHOR cancellation_rows
    PROPERTY Y1 prop_y1_a_type_that_needs_no_drop_is_never_listed ANCHOR drop_at_cancellation
    PROPERTY Y2 prop_y2_without_stored_or_type_facts_nothing_is_listed ANCHOR cancellation_rows
    PROPERTY Y3 prop_y3_every_stored_variable_that_may_need_drop_is_listed ANCHOR cancellation_rows
    PROPERTY Y4 prop_y4_another_fact_never_removes_a_row ANCHOR cancellation_drops *)

Inductive property := Holds | DoesNotHold | Undecided.
Inductive drop := Needed | DropUndecided.

Definition classify (needs_drop : property) : option drop :=
  match needs_drop with
  | Holds => Some Needed
  | Undecided => Some DropUndecided
  | DoesNotHold => None
  end.

Section Rows.

Variable body_of : nat -> option nat.

Definition rows_of_type (suspension variable body : nat) (fact : nat * nat * property)
  : list (nat * nat * drop) :=
  match fact with
  | (fact_variable, fact_body, needs_drop) =>
      if (fact_variable =? variable) && (fact_body =? body)
      then match classify needs_drop with
           | Some dropped => [(suspension, variable, dropped)]
           | None => []
           end
      else []
  end.

Definition rows_of_kept (types : list (nat * nat * property)) (stored : nat * nat)
  : list (nat * nat * drop) :=
  match stored with
  | (suspension, variable) =>
      match body_of suspension with
      | Some body => flat_map (rows_of_type suspension variable body) types
      | None => []
      end
  end.

Definition rows (kept : list (nat * nat)) (types : list (nat * nat * property))
  : list (nat * nat * drop) :=
  flat_map (rows_of_kept types) kept.

(** The exact content of the list, used by every theorem below. *)
Lemma a_row_is_listed_exactly_when_its_facts_exist :
  forall kept types suspension variable dropped,
  In (suspension, variable, dropped) (rows kept types) <->
  In (suspension, variable) kept /\
  exists body needs_drop,
    body_of suspension = Some body /\
    In (variable, body, needs_drop) types /\
    classify needs_drop = Some dropped.
Proof.
  intros kept types suspension variable dropped. unfold rows.
  rewrite in_flat_map. split.
  - intros [[stored_suspension stored_variable] [stored listed]].
    unfold rows_of_kept in listed.
    destruct (body_of stored_suspension) as [body |] eqn:suspends; [| contradiction].
    apply in_flat_map in listed.
    destruct listed as [[[fact_variable fact_body] needs_drop] [typed listed]].
    unfold rows_of_type in listed.
    destruct ((fact_variable =? stored_variable) && (fact_body =? body)) eqn:same;
      [| contradiction].
    destruct (classify needs_drop) as [found |] eqn:classified; [| contradiction].
    destruct listed as [equal | []].
    injection equal as same_suspension same_variable same_drop. subst.
    apply andb_true_iff in same. destruct same as [same_variable same_body].
    apply Nat.eqb_eq in same_variable. apply Nat.eqb_eq in same_body. subst.
    split; [exact stored |].
    exists body, needs_drop.
    split; [exact suspends | split; [exact typed | exact classified]].
  - intros [stored [body [needs_drop [suspends [typed classified]]]]].
    exists (suspension, variable). split; [exact stored |].
    unfold rows_of_kept. rewrite suspends.
    apply in_flat_map. exists (variable, body, needs_drop).
    split; [exact typed |].
    unfold rows_of_type. rewrite !Nat.eqb_refl. simpl. rewrite classified.
    left. reflexivity.
Qed.

(** Y0: every row rests on a stored fact for that suspension and on a
    type fact of the variable in the body that suspends there. *)
Theorem every_row_has_a_stored_fact_and_a_type_fact_in_the_suspending_body :
  forall kept types suspension variable dropped,
  In (suspension, variable, dropped) (rows kept types) ->
  In (suspension, variable) kept /\
  exists body needs_drop,
    body_of suspension = Some body /\
    In (variable, body, needs_drop) types /\
    classify needs_drop = Some dropped.
Proof.
  intros kept types suspension variable dropped listed.
  apply a_row_is_listed_exactly_when_its_facts_exist. exact listed.
Qed.

(** Y2: without stored facts, or without type facts, nothing is listed. *)
Theorem without_stored_or_type_facts_nothing_is_listed : forall kept types,
  rows [] types = [] /\ rows kept [] = [].
Proof.
  intros kept types. split; [reflexivity |].
  unfold rows. induction kept as [| stored rest hypothesis]; [reflexivity |].
  simpl. rewrite hypothesis. unfold rows_of_kept.
  destruct stored as [suspension variable].
  destruct (body_of suspension); reflexivity.
Qed.

(** Y3: a stored variable whose type needs, or may need, drop in the
    suspending body is listed. *)
Theorem every_stored_variable_that_may_need_drop_is_listed :
  forall kept types suspension variable body needs_drop dropped,
  In (suspension, variable) kept ->
  body_of suspension = Some body ->
  In (variable, body, needs_drop) types ->
  classify needs_drop = Some dropped ->
  In (suspension, variable, dropped) (rows kept types).
Proof.
  intros kept types suspension variable body needs_drop dropped stored suspends typed classified.
  apply a_row_is_listed_exactly_when_its_facts_exist.
  split; [exact stored |].
  exists body, needs_drop.
  split; [exact suspends | split; [exact typed | exact classified]].
Qed.

(** Y4: one more stored fact, or one more type fact, never removes a row. *)
Theorem another_fact_never_removes_a_row :
  forall kept types stored typed row,
  In row (rows kept types) ->
  In row (rows (stored :: kept) types) /\ In row (rows kept (typed :: types)).
Proof.
  intros kept types stored typed [[suspension variable] dropped] listed.
  apply a_row_is_listed_exactly_when_its_facts_exist in listed.
  destruct listed as [was_stored [body [needs_drop [suspends [was_typed classified]]]]].
  split; apply a_row_is_listed_exactly_when_its_facts_exist.
  - split; [right; exact was_stored |].
    exists body, needs_drop.
    split; [exact suspends | split; [exact was_typed | exact classified]].
  - split; [exact was_stored |].
    exists body, needs_drop.
    split; [exact suspends | split; [right; exact was_typed | exact classified]].
Qed.

End Rows.

(** Y1: a type that needs no drop is never listed; the other two answers
    are listed with their own label. *)
Theorem a_type_that_needs_no_drop_is_never_listed :
  classify DoesNotHold = None /\
  classify Holds = Some Needed /\
  classify Undecided = Some DropUndecided.
Proof.
  split; [reflexivity | split; reflexivity].
Qed.

Print Assumptions every_row_has_a_stored_fact_and_a_type_fact_in_the_suspending_body.
Print Assumptions a_type_that_needs_no_drop_is_never_listed.
Print Assumptions without_stored_or_type_facts_nothing_is_listed.
Print Assumptions every_stored_variable_that_may_need_drop_is_listed.
Print Assumptions another_fact_never_removes_a_row.
