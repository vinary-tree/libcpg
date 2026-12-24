From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat.
Import ListNotations.

(** libcpg's summary solver reads the callee of each call from the graph,
    where calls are resolved by name. The compiler's call resolutions
    replace that reading for the calls they are attached to. The same
    per-call replacement decides both the edges of the call graph, which
    fix the order in which functions are evaluated, and the callee each
    summary composes.

    A call is modelled by what the rule reads of it: the function it is
    written in, the function the graph resolved it to (if any), and what
    the compiler said about it (if a resolution is attached).

    PROPERTY F0 prop_f0_a_call_without_a_fact_keeps_its_syntactic_target ANCHOR callee_override
    PROPERTY F1 prop_f1_an_override_follows_the_compilers_answer ANCHOR callee_override
    PROPERTY F2 prop_f2_a_changed_edge_comes_from_an_overridden_call ANCHOR edge_changes
    PROPERTY F3 prop_f3_every_resolved_callee_is_an_edge_of_the_call_graph ANCHOR call_edges
    PROPERTY F4 prop_f4_without_overrides_the_call_graph_is_unchanged ANCHOR call_edges
    PROPERTY F5 prop_f5_facts_of_another_compilation_are_refused ANCHOR call_overrides *)

(** What the compiler resolved a call to, as the join reports it. *)
Inductive targets :=
  | One (definition : nat)
  | Elsewhere
  | OneOf
  | Unknown.

(** What that means for the solver. *)
Inductive chosen :=
  | Function (function : nat)
  | Outside
  | NoSingleFunction.

Definition callee_override (is_function : nat -> bool) (found : option targets)
  : option chosen :=
  match found with
  | None => None
  | Some (One definition) =>
      Some (if is_function definition then Function definition else NoSingleFunction)
  | Some Elsewhere => Some Outside
  | Some OneOf | Some Unknown => Some NoSingleFunction
  end.

Record call := {
  caller : nat;
  syntactic : option nat;
  compiler : option chosen;
}.

(** The callee the solver uses for a call. *)
Definition effective (site : call) : option nat :=
  match compiler site with
  | None => syntactic site
  | Some (Function function) => Some function
  | Some Outside | Some NoSingleFunction => None
  end.

Definition edge_of (target : call -> option nat) (site : call) : list (nat * nat) :=
  match target site with
  | Some callee => [(caller site, callee)]
  | None => []
  end.

(** The caller-to-callee edges of the call graph under one reading. *)
Definition edges (target : call -> option nat) (calls : list call) : list (nat * nat) :=
  flat_map (edge_of target) calls.

Lemma edge_membership : forall target calls from to,
  In (from, to) (edges target calls) <->
  exists site, In site calls /\ caller site = from /\ target site = Some to.
Proof.
  intros target calls from to. unfold edges. rewrite in_flat_map. split.
  - intros [site [member edge]]. exists site. split; [exact member |].
    unfold edge_of in edge. destruct (target site) as [callee |]; [| contradiction].
    destruct edge as [same | []]. injection same as same_caller same_callee.
    subst. split; reflexivity.
  - intros [site [member [same_caller resolved]]]. exists site. split; [exact member |].
    unfold edge_of. rewrite resolved. left. rewrite same_caller. reflexivity.
Qed.

(** F0: with no attached resolution there is no override, and a call
    without an override keeps the callee the graph gave it. *)
Theorem a_call_without_a_fact_keeps_its_syntactic_target :
  (forall is_function, callee_override is_function None = None) /\
  (forall site, compiler site = None -> effective site = syntactic site).
Proof.
  split; [reflexivity |].
  intros site absent. unfold effective. rewrite absent. reflexivity.
Qed.

(** F1: an attached resolution always gives an override, and the override
    says what the compiler said: a function only for exactly one definition
    that is a function of the graph, outside only for exactly one
    definition elsewhere, and no single function in every other case. *)
Theorem an_override_follows_the_compilers_answer : forall is_function found,
  exists decided, callee_override is_function (Some found) = Some decided /\
  match decided with
  | Function function => found = One function /\ is_function function = true
  | Outside => found = Elsewhere
  | NoSingleFunction =>
      found = OneOf \/ found = Unknown \/
      exists definition, found = One definition /\ is_function definition = false
  end.
Proof.
  intros is_function [definition | | |]; simpl.
  - destruct (is_function definition) eqn:represented.
    + exists (Function definition). split; [reflexivity | split; [reflexivity | exact represented]].
    + exists NoSingleFunction. split; [reflexivity |].
      right. right. exists definition. split; [reflexivity | exact represented].
  - exists Outside. split; reflexivity.
  - exists NoSingleFunction. split; [reflexivity | left; reflexivity].
  - exists NoSingleFunction. split; [reflexivity | right; left; reflexivity].
Qed.

(** F2: an edge of the graph's call graph that the overridden call graph
    lacks is the graph's reading of a call that has an override, and an
    edge only the overridden call graph has is a call the compiler
    resolved to that function. *)
Theorem a_changed_edge_comes_from_an_overridden_call : forall calls from to,
  (In (from, to) (edges syntactic calls) -> ~ In (from, to) (edges effective calls) ->
     exists site, In site calls /\ caller site = from /\ syntactic site = Some to /\
                  compiler site <> None) /\
  (In (from, to) (edges effective calls) -> ~ In (from, to) (edges syntactic calls) ->
     exists site, In site calls /\ caller site = from /\
                  compiler site = Some (Function to)).
Proof.
  intros calls from to. split.
  - intros before not_after.
    apply edge_membership in before. destruct before as [site [member [same_caller resolved]]].
    exists site. repeat split; try assumption.
    intro absent. apply not_after. apply edge_membership.
    exists site. repeat split; try assumption.
    unfold effective. rewrite absent. exact resolved.
  - intros after not_before.
    apply edge_membership in after. destruct after as [site [member [same_caller resolved]]].
    exists site. repeat split; try assumption.
    unfold effective in resolved.
    destruct (compiler site) as [[function | |] |] eqn:decided; try discriminate.
    + injection resolved as same. subst. reflexivity.
    + exfalso. apply not_before. apply edge_membership.
      exists site. repeat split; assumption.
Qed.

(** F3: whenever the solver is told that a call enters a function, the
    call graph it orders its work by has the edge from the function the
    call is written in to that function. *)
Theorem every_resolved_callee_is_an_edge_of_the_call_graph : forall calls site callee,
  In site calls -> effective site = Some callee ->
  In (caller site, callee) (edges effective calls).
Proof.
  intros calls site callee member resolved. apply edge_membership.
  exists site. repeat split; assumption.
Qed.

(** F4: when no call has an override, the call graph is the graph's own. *)
Theorem without_overrides_the_call_graph_is_unchanged : forall calls,
  (forall site, In site calls -> compiler site = None) ->
  edges effective calls = edges syntactic calls.
Proof.
  intros calls absent. unfold edges.
  induction calls as [| site rest hypothesis]; [reflexivity |]. simpl.
  rewrite hypothesis by (intros other member; apply absent; right; exact member).
  unfold edge_of, effective. rewrite (absent site (or_introl eq_refl)). reflexivity.
Qed.

(** F5: overrides are built only for the compilation the graph's source
    text belongs to; for any other, nothing is built. *)
Definition build (same_compilation : bool) (calls : list call) : option (list (nat * nat)) :=
  if same_compilation then Some (edges effective calls) else None.

Theorem facts_of_another_compilation_are_refused : forall calls,
  build false calls = None /\ build true calls = Some (edges effective calls).
Proof.
  intro calls. split; reflexivity.
Qed.

Print Assumptions a_call_without_a_fact_keeps_its_syntactic_target.
Print Assumptions an_override_follows_the_compilers_answer.
Print Assumptions a_changed_edge_comes_from_an_overridden_call.
Print Assumptions every_resolved_callee_is_an_edge_of_the_call_graph.
Print Assumptions without_overrides_the_call_graph_is_unchanged.
Print Assumptions facts_of_another_compilation_are_refused.
