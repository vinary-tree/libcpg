From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Resolution rows record which definition a call reaches and which marker
    traits a variable's type has. They travel as four more frame kinds of a
    minor-1 place-use file. This model states when a set of resolution rows
    is accepted.

    Call kinds: 1 static (free function or inherent method), 2 trait method
    resolved to an impl's method, 3 trait method resolved to the body the
    trait provides, 4 virtual (through a dyn pointer), 5 generic (decided
    per instantiation), 6 builtin, 7 indirect (the callee is a value),
    8 unresolved. A definition is a number; 0 names no definition.

    PROPERTY V0 prop_v0_decoding_returns_exactly_the_encoded_rows ANCHOR frames
    PROPERTY V1 prop_v1_a_call_is_accepted_exactly_when_it_is_valid ANCHOR validate_call
    PROPERTY V2 prop_v2_an_exact_call_names_one_definition_and_has_no_candidates ANCHOR validate_call
    PROPERTY V3 prop_v3_an_open_call_names_no_definition ANCHOR validate_call
    PROPERTY V4 prop_v4_candidates_are_numbered_from_zero_without_gaps ANCHOR check_closed
    PROPERTY V5 prop_v5_a_candidate_without_an_open_call_is_refused ANCHOR check_closed
    PROPERTY V6 prop_v6_a_copy_type_never_needs_dropping ANCHOR validate_local_type
    PROPERTY V7 prop_v7_one_ledger_counts_calls_and_variables_together ANCHOR check_closed *)

Record Call := {
  body : nat;
  block : nat;
  kind : nat;
  trait_method : bool;
  target_in_source : bool;
  complete : bool;
  candidates : nat;
  declared : nat;
  resolved : nat;
  call_start : nat;
  call_end : nat;
  target_start : nat;
  target_end : nat
}.

(** The frame stores the numeric fields in this order; the three flags
    share one byte. *)
Definition fields (call : Call) : list nat * (bool * bool * bool) :=
  ([body call; block call; kind call; candidates call; declared call; resolved call;
    call_start call; call_end call; target_start call; target_end call],
   (trait_method call, target_in_source call, complete call)).

Definition of_fields (stored : list nat * (bool * bool * bool)) : option Call :=
  match stored with
  | ([a; b; c; d; e; f; g; h; i; j], (x, y, z)) =>
      Some (Build_Call a b c x y z d e f g h i j)
  | _ => None
  end.

(** V0: reading back a written call returns the call. *)
Theorem reading_a_written_call_returns_it : forall call,
  of_fields (fields call) = Some call.
Proof. intros []. reflexivity. Qed.

Definition in_source (source_bytes first last : nat) : bool :=
  (first <? last) && (last <=? source_bytes).

Definition exact (call : Call) : bool :=
  (kind call =? 1) || (kind call =? 2) || (kind call =? 3).

Definition open (call : Call) : bool := (kind call =? 4) || (kind call =? 5).

Definition named (call : Call) : bool := negb (declared call =? 0).

Definition reached (call : Call) : bool := negb (resolved call =? 0).

(** What each kind requires of the two definitions and the trait flag. *)
Definition kind_rules (call : Call) : bool :=
  match kind call with
  | 1 => named call && negb (trait_method call) && (resolved call =? declared call)
  | 2 => named call && trait_method call && reached call
         && negb (resolved call =? declared call)
  | 3 => named call && trait_method call && (resolved call =? declared call)
  | 4 | 5 => named call && trait_method call && negb (reached call)
  | 6 | 8 => named call && negb (reached call)
  | 7 => negb (named call) && negb (trait_method call) && negb (reached call)
  | _ => false
  end.

Definition target_rule (source_bytes : nat) (call : Call) : bool :=
  if target_in_source call
  then in_source source_bytes (target_start call) (target_end call)
  else (target_start call =? 0) && (target_end call =? 0).

Definition valid (bodies source_bytes : nat) (call : Call) : bool :=
  (body call <? bodies)
  && kind_rules call
  && in_source source_bytes (call_start call) (call_end call)
  && (open call || ((candidates call =? 0) && negb (complete call)))
  && (exact call || negb (target_in_source call))
  && target_rule source_bytes call.

(** V1: a call is accepted exactly when it names a body of the file, obeys
    the rules of its kind, lies in the source, carries candidates only when
    open, and carries a target range only when exact. *)
Theorem a_call_is_accepted_exactly_when_it_is_valid : forall bodies source_bytes call,
  valid bodies source_bytes call = true <->
  body call < bodies /\ kind_rules call = true /\
  call_start call < call_end call <= source_bytes /\
  (open call = true \/ (candidates call = 0 /\ complete call = false)) /\
  (exact call = true \/ target_in_source call = false) /\
  target_rule source_bytes call = true.
Proof.
  intros bodies source_bytes call. unfold valid, in_source.
  rewrite !andb_true_iff, !orb_true_iff, !andb_true_iff, !negb_true_iff,
    !Nat.ltb_lt, !Nat.leb_le, !Nat.eqb_eq.
  tauto.
Qed.

(** V2: an accepted exact call names one definition and has no candidates. *)
Theorem an_exact_call_names_one_definition_and_has_no_candidates :
  forall bodies source_bytes call,
  valid bodies source_bytes call = true -> exact call = true ->
  resolved call <> 0 /\ candidates call = 0 /\ complete call = false.
Proof.
  intros bodies source_bytes call accepted is_exact.
  apply a_call_is_accepted_exactly_when_it_is_valid in accepted.
  destruct accepted as (_ & rules & _ & only_open & _ & _).
  unfold exact in is_exact. unfold kind_rules, named, reached in rules.
  assert (open call = false) as closed.
  { unfold open. rewrite !orb_true_iff, !Nat.eqb_eq in is_exact.
    destruct is_exact as [[one | two] | three]; rewrite ?one, ?two, ?three; reflexivity. }
  destruct only_open as [is_open | [none incomplete]];
    [rewrite closed in is_open; discriminate |].
  split; [| split; assumption].
  rewrite !orb_true_iff, !Nat.eqb_eq in is_exact.
  destruct is_exact as [[one | two] | three];
    rewrite ?one, ?two, ?three in rules;
    rewrite !andb_true_iff, ?negb_true_iff, ?Nat.eqb_eq, ?Nat.eqb_neq in rules.
  - destruct rules as [[is_named _] same]. rewrite same. exact is_named.
  - destruct rules as [[[_ _] is_reached] _]. exact is_reached.
  - destruct rules as [[is_named _] same]. rewrite same. exact is_named.
Qed.

(** V3: an accepted open call names no definition and carries no target
    range; and only an open call has candidates. *)
Theorem an_open_call_names_no_definition : forall bodies source_bytes call,
  valid bodies source_bytes call = true -> open call = true ->
  resolved call = 0 /\ target_in_source call = false /\
  target_start call = 0 /\ target_end call = 0.
Proof.
  intros bodies source_bytes call accepted is_open.
  apply a_call_is_accepted_exactly_when_it_is_valid in accepted.
  destruct accepted as (_ & rules & _ & _ & only_exact & target).
  assert (exact call = false) as inexact.
  { unfold open in is_open. unfold exact.
    rewrite !orb_true_iff, !Nat.eqb_eq in is_open.
    destruct is_open as [four | five]; rewrite ?four, ?five; reflexivity. }
  destruct only_exact as [is_exact | no_target];
    [rewrite inexact in is_exact; discriminate |].
  unfold target_rule in target. rewrite no_target in target.
  rewrite andb_true_iff, !Nat.eqb_eq in target.
  unfold open in is_open. unfold kind_rules, reached in rules.
  rewrite !orb_true_iff, !Nat.eqb_eq in is_open.
  assert (resolved call = 0) as none.
  { destruct is_open as [four | five]; rewrite ?four, ?five in rules;
      rewrite !andb_true_iff, negb_true_iff, negb_false_iff, Nat.eqb_eq in rules;
      tauto. }
  tauto.
Qed.

Theorem only_an_open_call_has_candidates : forall bodies source_bytes call,
  valid bodies source_bytes call = true -> 0 < candidates call -> open call = true.
Proof.
  intros bodies source_bytes call accepted some.
  apply a_call_is_accepted_exactly_when_it_is_valid in accepted.
  destruct accepted as (_ & _ & _ & [is_open | [none _]] & _); [exact is_open | lia].
Qed.

(** The decoder reads a call's candidates in order and expects the next
    index each time. It returns how many it read, or nothing at a gap. *)
Fixpoint numbered_from (expected : nat) (indices : list nat) : option nat :=
  match indices with
  | [] => Some expected
  | index :: rest =>
      if index =? expected then numbered_from (S expected) rest else None
  end.

Lemma numbered_from_reads_a_run : forall indices expected count,
  numbered_from expected indices = Some count <->
  expected <= count /\ indices = seq expected (count - expected).
Proof.
  induction indices as [| index rest hypothesis]; intros expected count; simpl.
  - split.
    + intro same. injection same as same. subst. rewrite Nat.sub_diag. split; [lia | reflexivity].
    + intros [bound empty]. destruct (count - expected) as [| more] eqn:difference.
      * f_equal. lia.
      * discriminate.
  - destruct (index =? expected) eqn:next.
    + apply Nat.eqb_eq in next. subst. rewrite hypothesis. split.
      * intros [bound run]. split; [lia |].
        replace (count - expected) with (S (count - S expected)) by lia.
        simpl. f_equal. exact run.
      * intros [bound run]. destruct (count - expected) as [| more] eqn:difference;
          [discriminate |].
        simpl in run. injection run as run. split; [lia |].
        replace (count - S expected) with more by lia. exact run.
    + apply Nat.eqb_neq in next. split; [discriminate |].
      intros [bound run]. destruct (count - expected) as [| more]; [discriminate |].
      simpl in run. injection run as first _. contradiction.
Qed.

(** V4: a call's candidates are accepted exactly when their indices are
    0, 1, ... up to the call's count, in order and without a gap. *)
Theorem candidates_are_numbered_from_zero_without_gaps : forall indices count,
  numbered_from 0 indices = Some count <-> indices = seq 0 count.
Proof.
  intros indices count. rewrite numbered_from_reads_a_run, Nat.sub_0_r.
  split; [tauto | intro run; split; [lia | exact run]].
Qed.

Record Candidate := { owner_body : nat; owner_block : nat; index : nat }.

Definition owns (call : Call) (candidate : Candidate) : bool :=
  (owner_body candidate =? body call) && (owner_block candidate =? block call).

Definition indices_of (call : Call) (rows : list Candidate) : list nat :=
  map index (filter (owns call) rows).

(** The set is closed when every call's candidates are numbered up to its
    count and every candidate belongs to some call. *)
Definition closed (calls : list Call) (rows : list Candidate) : bool :=
  forallb (fun call =>
    match numbered_from 0 (indices_of call rows) with
    | Some count => count =? candidates call
    | None => false
    end) calls
  && forallb (fun candidate => existsb (fun call => owns call candidate) calls) rows.

(** V5: in a closed set of accepted calls, every candidate belongs to an
    open call. A candidate without a call, or attached to an exact call,
    makes the set refused. *)
Theorem every_candidate_belongs_to_an_open_call :
  forall bodies source_bytes calls rows candidate,
  closed calls rows = true ->
  (forall call, In call calls -> valid bodies source_bytes call = true) ->
  In candidate rows ->
  exists call, In call calls /\ owns call candidate = true /\ open call = true.
Proof.
  intros bodies source_bytes calls rows candidate is_closed accepted present.
  unfold closed in is_closed. rewrite andb_true_iff, !forallb_forall in is_closed.
  destruct is_closed as [counted owned].
  specialize (owned candidate present). rewrite existsb_exists in owned.
  destruct owned as (call & member & mine).
  exists call. split; [exact member | split; [exact mine |]].
  apply (only_an_open_call_has_candidates bodies source_bytes); [exact (accepted call member) |].
  specialize (counted call member).
  destruct (numbered_from 0 (indices_of call rows)) as [count |] eqn:run; [| discriminate].
  apply Nat.eqb_eq in counted. subst.
  apply candidates_are_numbered_from_zero_without_gaps in run.
  assert (In (index candidate) (indices_of call rows)) as listed.
  { unfold indices_of. apply in_map. apply filter_In. split; assumption. }
  rewrite run in listed. apply in_seq in listed. lia.
Qed.

Theorem a_candidate_without_a_call_is_refused : forall calls rows candidate,
  In candidate rows ->
  (forall call, In call calls -> owns call candidate = false) ->
  closed calls rows = false.
Proof.
  intros calls rows candidate present orphan.
  destruct (closed calls rows) eqn:is_closed; [| reflexivity].
  unfold closed in is_closed. rewrite andb_true_iff, !forallb_forall in is_closed.
  destruct is_closed as [_ owned]. specialize (owned candidate present).
  rewrite existsb_exists in owned. destruct owned as (call & member & mine).
  rewrite (orphan call member) in mine. discriminate.
Qed.

(** Type facts of a variable: each property is 1 (holds), 2 (does not
    hold) or 3 (undecided). *)
Record LocalType := {
  local_body : nat;
  copy : nat;
  send : nat;
  sync : nat;
  needs_drop : nat;
  declaration_start : nat;
  declaration_end : nat
}.

Definition code (value : nat) : bool := (1 <=? value) && (value <=? 3).

Definition local_valid (bodies source_bytes : nat) (local : LocalType) : bool :=
  (local_body local <? bodies)
  && code (copy local) && code (send local) && code (sync local) && code (needs_drop local)
  && negb ((copy local =? 1) && (needs_drop local =? 1))
  && in_source source_bytes (declaration_start local) (declaration_end local).

(** V6: an accepted variable row never claims both that its type is Copy
    and that it needs dropping. *)
Theorem a_copy_type_never_needs_dropping : forall bodies source_bytes local,
  local_valid bodies source_bytes local = true ->
  copy local = 1 -> needs_drop local <> 1.
Proof.
  intros bodies source_bytes local accepted is_copy needs.
  unfold local_valid in accepted. rewrite !andb_true_iff, negb_true_iff in accepted.
  destruct accepted as [[_ both] _].
  rewrite is_copy, needs in both. discriminate.
Qed.

Theorem a_variable_row_is_accepted_exactly_when_it_is_valid :
  forall bodies source_bytes local,
  local_valid bodies source_bytes local = true <->
  local_body local < bodies /\
  code (copy local) = true /\ code (send local) = true /\
  code (sync local) = true /\ code (needs_drop local) = true /\
  ~ (copy local = 1 /\ needs_drop local = 1) /\
  declaration_start local < declaration_end local <= source_bytes.
Proof.
  intros bodies source_bytes local. unfold local_valid, in_source.
  rewrite !andb_true_iff, negb_true_iff, andb_false_iff, !Nat.ltb_lt, !Nat.leb_le,
    !Nat.eqb_neq.
  destruct (Nat.eq_dec (copy local) 1); destruct (Nat.eq_dec (needs_drop local) 1); tauto.
Qed.

Record Ledger := { visited : nat; emitted : nat; excluded : nat }.

Definition rows_of (target : nat) (bodies_of_rows : list nat) : nat :=
  length (filter (fun row => row =? target) bodies_of_rows).

(** One ledger per body counts its calls and its variables together. *)
Definition closes (target : nat) (call_bodies local_bodies : list nat) (ledger : Ledger) : bool :=
  (visited ledger =? emitted ledger + excluded ledger)
  && (emitted ledger =? rows_of target call_bodies + rows_of target local_bodies).

(** V7: a closing ledger accounts for every call and every variable the
    producer visited in its body: each was emitted or counted as excluded. *)
Theorem one_ledger_counts_calls_and_variables_together :
  forall target call_bodies local_bodies ledger,
  closes target call_bodies local_bodies ledger = true ->
  visited ledger =
    rows_of target call_bodies + rows_of target local_bodies + excluded ledger.
Proof.
  intros target call_bodies local_bodies ledger is_closed. unfold closes in is_closed.
  rewrite andb_true_iff, !Nat.eqb_eq in is_closed. lia.
Qed.

Theorem a_ledger_that_ignores_variables_does_not_close :
  forall target call_bodies local_bodies ledger,
  0 < rows_of target local_bodies ->
  emitted ledger = rows_of target call_bodies ->
  closes target call_bodies local_bodies ledger = false.
Proof.
  intros target call_bodies local_bodies ledger some only_calls.
  unfold closes. rewrite only_calls.
  replace (rows_of target call_bodies =? rows_of target call_bodies + rows_of target local_bodies)
    with false by (symmetry; apply Nat.eqb_neq; lia).
  apply andb_false_r.
Qed.

Print Assumptions reading_a_written_call_returns_it.
Print Assumptions a_call_is_accepted_exactly_when_it_is_valid.
Print Assumptions an_exact_call_names_one_definition_and_has_no_candidates.
Print Assumptions an_open_call_names_no_definition.
Print Assumptions only_an_open_call_has_candidates.
Print Assumptions candidates_are_numbered_from_zero_without_gaps.
Print Assumptions every_candidate_belongs_to_an_open_call.
Print Assumptions a_candidate_without_a_call_is_refused.
Print Assumptions a_copy_type_never_needs_dropping.
Print Assumptions a_variable_row_is_accepted_exactly_when_it_is_valid.
Print Assumptions one_ledger_counts_calls_and_variables_together.
Print Assumptions a_ledger_that_ignores_variables_does_not_close.
