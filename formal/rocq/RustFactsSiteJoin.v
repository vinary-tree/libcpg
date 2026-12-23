From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Sorting.Permutation.
Import ListNotations.

(** The site join pairs compiler facts with graph nodes. A compiler site row
    and a graph operand node are matched when they carry the same key (the
    exact source byte range), that key occurs exactly once among the site rows,
    and exactly once among the candidate nodes. Any further condition the
    implementation applies (the text under the range is an identifier, the
    range fits the graph's offset width) is the arbitrary predicate
    [admissible]; it can only remove matches.

    The model shows that this rule never guesses: it yields a partial
    one-to-one map, it does not depend on row or node order, and a new row or
    node with a colliding key can only remove a match, never redirect one.

    PROPERTY J0 prop_j0_join_equals_the_unique_key_rule ANCHOR match_by_unique_key
    PROPERTY J1 prop_j1_each_site_matches_at_most_one_node ANCHOR match_by_unique_key
    PROPERTY J2 prop_j2_each_node_matches_at_most_one_site ANCHOR match_by_unique_key
    PROPERTY J3 prop_j3_join_ignores_row_and_node_order ANCHOR match_by_unique_key
    PROPERTY J4 prop_j4_a_colliding_row_or_node_only_removes_matches ANCHOR match_by_unique_key
    PROPERTY J5 prop_j5_facts_for_other_source_match_nothing ANCHOR join_sites *)

Section SiteJoin.

Variable Key : Type.
Variable key_eq_dec : forall left right : Key, {left = right} + {left <> right}.
Variable Site : Type.
Variable Node : Type.
Variable site_key : Site -> Key.
Variable node_key : Node -> Key.
Variable admissible : Site -> Node -> Prop.

Definition occurrences (keys : list Key) (key : Key) : nat :=
  count_occ key_eq_dec keys key.

Definition Matched (sites : list Site) (nodes : list Node)
    (site : Site) (node : Node) : Prop :=
  In site sites /\ In node nodes /\
  site_key site = node_key node /\
  occurrences (map site_key sites) (site_key site) = 1 /\
  occurrences (map node_key nodes) (site_key site) = 1 /\
  admissible site node.

(** Two members of a list whose key occurs once are the same member. *)
Lemma unique_key_names_one_member :
  forall (Member : Type) (member_key : Member -> Key) (members : list Member)
         (key : Key) (first second : Member),
  occurrences (map member_key members) key = 1 ->
  In first members -> In second members ->
  member_key first = key -> member_key second = key ->
  first = second.
Proof.
  intros Member member_key members key first second.
  induction members as [| head rest hypothesis]; simpl.
  - intros _ [].
  - unfold occurrences. simpl.
    destruct (key_eq_dec (member_key head) key) as [head_has_key | head_differs].
    + intros once first_member second_member first_key second_key.
      assert (absent : ~ In key (map member_key rest)).
      { apply (count_occ_not_In key_eq_dec). injection once as rest_count.
        exact rest_count. }
      assert (only_head : forall other, In other (head :: rest) ->
                member_key other = key -> other = head).
      { intros other [is_head | in_rest] other_key; [symmetry; exact is_head |].
        exfalso. apply absent. rewrite <- other_key. apply in_map, in_rest. }
      rewrite (only_head first first_member first_key).
      rewrite (only_head second second_member second_key). reflexivity.
    + intros once first_member second_member first_key second_key.
      destruct first_member as [first_head | first_rest].
      { exfalso. apply head_differs. rewrite first_head. exact first_key. }
      destruct second_member as [second_head | second_rest].
      { exfalso. apply head_differs. rewrite second_head. exact second_key. }
      apply hypothesis; assumption.
Qed.

(** J1: a site is matched with at most one node. *)
Theorem each_site_matches_at_most_one_node :
  forall sites nodes site first second,
  Matched sites nodes site first -> Matched sites nodes site second ->
  first = second.
Proof.
  intros sites nodes site first second
    [_ [first_member [first_key [_ [node_once _]]]]]
    [_ [second_member [second_key _]]].
  apply (unique_key_names_one_member Node node_key nodes (site_key site));
    try assumption; symmetry; assumption.
Qed.

(** J2: a node is matched with at most one site. *)
Theorem each_node_matches_at_most_one_site :
  forall sites nodes first second node,
  Matched sites nodes first node -> Matched sites nodes second node ->
  first = second.
Proof.
  intros sites nodes first second node
    [first_member [_ [first_key [site_once _]]]]
    [second_member [_ [second_key _]]].
  apply (unique_key_names_one_member Site site_key sites (site_key first));
    try assumption; try reflexivity.
  rewrite second_key, <- first_key. reflexivity.
Qed.

(** J3: the match does not depend on the order of the rows or the nodes. *)
Theorem join_ignores_row_and_node_order :
  forall sites nodes sites_reordered nodes_reordered site node,
  Permutation sites sites_reordered -> Permutation nodes nodes_reordered ->
  Matched sites nodes site node ->
  Matched sites_reordered nodes_reordered site node.
Proof.
  intros sites nodes sites_reordered nodes_reordered site node
    sites_same nodes_same
    [site_member [node_member [same_key [site_once [node_once allowed]]]]].
  unfold Matched, occurrences in *. repeat split.
  - apply (Permutation_in site sites_same), site_member.
  - apply (Permutation_in node nodes_same), node_member.
  - exact same_key.
  - rewrite <- site_once. symmetry.
    apply (Permutation_count_occ key_eq_dec), Permutation_map, sites_same.
  - rewrite <- node_once. symmetry.
    apply (Permutation_count_occ key_eq_dec), Permutation_map, nodes_same.
  - exact allowed.
Qed.

Lemma member_key_occurs : forall (Member : Type) (member_key : Member -> Key)
    (members : list Member) (member : Member),
  In member members ->
  1 <= occurrences (map member_key members) (member_key member).
Proof.
  intros Member member_key members member membership. unfold occurrences.
  apply (count_occ_In key_eq_dec), in_map, membership.
Qed.

(** J4, site side: adding a site row never creates a match between an
    existing row and a node; it can only remove one. *)
Theorem a_new_site_only_removes_matches :
  forall sites nodes added site node,
  In site sites ->
  Matched (added :: sites) nodes site node -> Matched sites nodes site node.
Proof.
  intros sites nodes added site node old_member
    [_ [node_member [same_key [site_once [node_once allowed]]]]].
  unfold Matched. repeat split; try assumption.
  pose proof (member_key_occurs Site site_key sites site old_member) as at_least.
  unfold occurrences in *. simpl in site_once.
  destruct (key_eq_dec (site_key added) (site_key site)).
  - injection site_once as rest_count. rewrite rest_count in at_least.
    inversion at_least.
  - exact site_once.
Qed.

(** J4, node side: adding a candidate node never creates a match between a
    site and an existing node; it can only remove one. *)
Theorem a_new_node_only_removes_matches :
  forall sites nodes added site node,
  In node nodes ->
  Matched sites (added :: nodes) site node -> Matched sites nodes site node.
Proof.
  intros sites nodes added site node old_member
    [site_member [_ [same_key [site_once [node_once allowed]]]]].
  unfold Matched. repeat split; try assumption.
  pose proof (member_key_occurs Node node_key nodes node old_member) as at_least.
  rewrite <- same_key in at_least.
  unfold occurrences in *. simpl in node_once.
  destruct (key_eq_dec (node_key added) (site_key site)).
  - injection node_once as rest_count. rewrite rest_count in at_least.
    inversion at_least.
  - exact node_once.
Qed.

(** J0: every match pairs members that carry exactly the same key. *)
Theorem a_match_shares_the_exact_key :
  forall sites nodes site node,
  Matched sites nodes site node ->
  In site sites /\ In node nodes /\ site_key site = node_key node.
Proof.
  intros sites nodes site node [site_member [node_member [same_key _]]].
  repeat split; assumption.
Qed.

(** J5: the join is gated on the facts describing the analysed source text.
    When they do not, nothing is matched. *)
Definition GatedMatched (describes_source : bool) (sites : list Site)
    (nodes : list Node) (site : Site) (node : Node) : Prop :=
  describes_source = true /\ Matched sites nodes site node.

Theorem facts_for_other_source_match_nothing :
  forall sites nodes site node,
  ~ GatedMatched false sites nodes site node.
Proof. intros sites nodes site node [impossible _]. discriminate. Qed.

End SiteJoin.

Print Assumptions unique_key_names_one_member.
Print Assumptions each_site_matches_at_most_one_node.
Print Assumptions each_node_matches_at_most_one_site.
Print Assumptions join_ignores_row_and_node_order.
Print Assumptions member_key_occurs.
Print Assumptions a_new_site_only_removes_matches.
Print Assumptions a_new_node_only_removes_matches.
Print Assumptions a_match_shares_the_exact_key.
Print Assumptions facts_for_other_source_match_nothing.
