From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Ingestion turns published file bytes into a carrier of compiler facts that
    libcpg analyses may use. It is the conjunction of three independent checks:
    the producer receipt (RustFactsReceipt.v), canonical decoding of the wire
    rows against the caller's source bytes, and a consumer-side bound on every
    row. This model abstracts the first two as booleans, because each has its
    own model, and states what the carrier may contain.

    A site row is a Copy or Move use of a local at a source byte range. The
    carrier keeps a row only as a typed relation with a range inside the
    source text, so no later consumer needs to re-check either.

    PROPERTY I0 prop_i0_admitted_iff_every_gate_holds ANCHOR ingest_published
    PROPERTY I1 prop_i1_rejection_yields_no_carrier ANCHOR ingest_published
    PROPERTY I2 prop_i2_carrier_rows_are_exactly_the_decoded_rows ANCHOR ingest_published
    PROPERTY I3 prop_i3_every_carried_site_is_typed_and_in_source ANCHOR admit_site
    PROPERTY I4 prop_i4_carrier_is_bound_to_the_callers_source ANCHOR ingest_published *)

Record Site := {
  start_byte : nat;
  end_byte : nat;
  relation : nat
}.

Definition copy_relation : nat := 1.
Definition move_relation : nat := 2.

(** A row is admissible when its relation is Copy or Move and its byte range
    is non-empty and inside a source of the given length. *)
Definition site_ok (source_length : nat) (site : Site) : bool :=
  ((relation site =? copy_relation) || (relation site =? move_relation)) &&
  (start_byte site <? end_byte site) &&
  (end_byte site <=? source_length).

Definition Site_ok (source_length : nat) (site : Site) : Prop :=
  (relation site = copy_relation \/ relation site = move_relation) /\
  start_byte site < end_byte site /\
  end_byte site <= source_length.

Lemma site_ok_iff : forall source_length site,
  site_ok source_length site = true <-> Site_ok source_length site.
Proof.
  intros source_length site. unfold site_ok, Site_ok.
  rewrite !andb_true_iff, orb_true_iff, !Nat.eqb_eq, Nat.ltb_lt, Nat.leb_le.
  tauto.
Qed.

(** The three gates. [decoded] is [None] when canonical decoding refused. *)
Definition ingest (receipt_ok : bool) (decoded : option (list Site))
    (source_length : nat) : option (list Site) :=
  if receipt_ok then
    match decoded with
    | Some sites =>
        if forallb (site_ok source_length) sites then Some sites else None
    | None => None
    end
  else None.

(** I0: a carrier exists exactly when the receipt was accepted, decoding
    succeeded, and every row is admissible. *)
Theorem admitted_iff_every_gate_holds :
  forall receipt_ok decoded source_length,
  (exists carrier, ingest receipt_ok decoded source_length = Some carrier) <->
  receipt_ok = true /\
  exists sites, decoded = Some sites /\
    Forall (Site_ok source_length) sites.
Proof.
  intros receipt_ok decoded source_length. unfold ingest. split.
  - intros [carrier admitted]. destruct receipt_ok; [| discriminate].
    destruct decoded as [sites |]; [| discriminate].
    destruct (forallb (site_ok source_length) sites) eqn:all_ok;
      [| discriminate].
    split; [reflexivity |]. exists sites. split; [reflexivity |].
    apply Forall_forall. intros site member.
    apply site_ok_iff. rewrite forallb_forall in all_ok. apply all_ok, member.
  - intros [accepted [sites [decoded_some every_ok]]]. subst.
    assert (all_ok : forallb (site_ok source_length) sites = true).
    { apply forallb_forall. intros site member. apply site_ok_iff.
      rewrite Forall_forall in every_ok. apply every_ok, member. }
    rewrite all_ok. exists sites. reflexivity.
Qed.

(** I1: any failed gate yields no carrier at all, never a partial one. *)
Theorem refused_receipt_yields_no_carrier : forall decoded source_length,
  ingest false decoded source_length = None.
Proof. reflexivity. Qed.

Theorem refused_decode_yields_no_carrier : forall receipt_ok source_length,
  ingest receipt_ok None source_length = None.
Proof. intros [|] source_length; reflexivity. Qed.

Theorem inadmissible_row_yields_no_carrier :
  forall receipt_ok sites source_length site,
  In site sites -> site_ok source_length site = false ->
  ingest receipt_ok (Some sites) source_length = None.
Proof.
  intros receipt_ok sites source_length site member bad. unfold ingest.
  destruct receipt_ok; [| reflexivity].
  destruct (forallb (site_ok source_length) sites) eqn:all_ok; [| reflexivity].
  rewrite forallb_forall in all_ok. rewrite (all_ok site member) in bad.
  discriminate.
Qed.

(** I2: the carrier holds exactly the decoded rows, in the decoded order.
    Ingestion neither drops, adds nor reorders rows. *)
Theorem carrier_rows_are_exactly_the_decoded_rows :
  forall receipt_ok decoded source_length carrier,
  ingest receipt_ok decoded source_length = Some carrier ->
  decoded = Some carrier.
Proof.
  intros receipt_ok decoded source_length carrier admitted. unfold ingest in admitted.
  destruct receipt_ok; [| discriminate].
  destruct decoded as [sites |]; [| discriminate].
  destruct (forallb (site_ok source_length) sites); [| discriminate].
  injection admitted as same. subst. reflexivity.
Qed.

(** I3: every carried row is a Copy or a Move at a non-empty range inside the
    source text. *)
Theorem every_carried_site_is_typed_and_in_source :
  forall receipt_ok decoded source_length carrier site,
  ingest receipt_ok decoded source_length = Some carrier ->
  In site carrier -> Site_ok source_length site.
Proof.
  intros receipt_ok decoded source_length carrier site admitted member.
  assert (exists_carrier :
    exists c, ingest receipt_ok decoded source_length = Some c)
    by (exists carrier; exact admitted).
  apply admitted_iff_every_gate_holds in exists_carrier.
  destruct exists_carrier as [_ [sites [decoded_some every_ok]]].
  apply carrier_rows_are_exactly_the_decoded_rows in admitted.
  rewrite decoded_some in admitted. injection admitted as same. subst.
  rewrite Forall_forall in every_ok. apply every_ok, member.
Qed.

(** I4: a carrier exists only under an accepted receipt. By
    RustFactsReceipt.accepted_receipt_binds_every_field that receipt names the
    digest of the caller's source bytes, so a carrier is bound to them. *)
Theorem carrier_requires_an_accepted_receipt :
  forall receipt_ok decoded source_length carrier,
  ingest receipt_ok decoded source_length = Some carrier ->
  receipt_ok = true.
Proof.
  intros receipt_ok decoded source_length carrier admitted.
  destruct receipt_ok; [reflexivity | discriminate].
Qed.

Print Assumptions site_ok_iff.
Print Assumptions admitted_iff_every_gate_holds.
Print Assumptions refused_receipt_yields_no_carrier.
Print Assumptions refused_decode_yields_no_carrier.
Print Assumptions inadmissible_row_yields_no_carrier.
Print Assumptions carrier_rows_are_exactly_the_decoded_rows.
Print Assumptions every_carried_site_is_typed_and_in_source.
Print Assumptions carrier_requires_an_accepted_receipt.
