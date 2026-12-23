From Stdlib Require Import Bool.Bool Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** A published fact file is a fixed-size producer receipt followed by the
    canonical wire artifact. The receipt binds four things to the wire bytes:
    the digest of the worker binary that produced them, the digest of the
    source bytes they describe, the digest of the wire bytes themselves, and
    the unit identity that the wire header carries. This model states when a
    receipt is accepted. Bytes are natural numbers and the digest is an
    arbitrary function, so every statement holds for any digest; collision
    resistance is a property of SHA-256 and is outside the model. The model
    covers the byte-level check only. It grants no producer authority, and the
    canonical decoding of the wire bytes is a separate check.

    PROPERTY R0 prop_r0_check_matches_independent_predicate ANCHOR check_receipt
    PROPERTY R1 prop_r1_encoded_receipt_is_accepted ANCHOR encode_receipt
    PROPERTY R2 prop_r2_accepted_receipt_binds_every_field ANCHOR check_receipt
    PROPERTY R3 prop_r3_any_single_field_change_is_refused ANCHOR check_receipt
    PROPERTY R4 prop_r4_wire_length_outside_bounds_is_refused ANCHOR check_receipt *)

Fixpoint bytes_eqb (left right : list nat) : bool :=
  match left, right with
  | [], [] => true
  | first_left :: rest_left, first_right :: rest_right =>
      (first_left =? first_right) && bytes_eqb rest_left rest_right
  | _, _ => false
  end.

Lemma bytes_eqb_iff : forall left right,
  bytes_eqb left right = true <-> left = right.
Proof.
  induction left as [| first_left rest_left hypothesis_left];
    destruct right as [| first_right rest_right]; simpl;
    try (split; [reflexivity | reflexivity]);
    try (split; [discriminate | discriminate]).
  rewrite andb_true_iff, Nat.eqb_eq, hypothesis_left. split.
  - intros [first_equal rest_equal]. subst. reflexivity.
  - intro both_equal. injection both_equal as first_equal rest_equal.
    split; assumption.
Qed.

Section Receipt.

Variable digest : list nat -> list nat.

(** The fixed header fields, after the byte layout has been split. *)
Record Header := {
  magic : list nat;
  version : nat;
  header_length : nat;
  wire_length : nat;
  worker_digest : list nat;
  source_digest : list nat;
  wire_digest : list nat;
  unit_identity : list nat
}.

Definition receipt_magic : list nat := [76; 67; 80; 71; 82; 80; 49; 0].
Definition receipt_version : nat := 1.
Definition receipt_header_length : nat := 144.
Definition wire_header_length : nat := 96.

(** The unit identity occupies bytes 64 to 95 of the wire header. *)
Definition unit_of (wire : list nat) : list nat := firstn 32 (skipn 64 wire).

Definition encode (wire source worker : list nat) : Header :=
  {| magic := receipt_magic;
     version := receipt_version;
     header_length := receipt_header_length;
     wire_length := length wire;
     worker_digest := worker;
     source_digest := digest source;
     wire_digest := digest wire;
     unit_identity := unit_of wire |}.

Definition Valid (header : Header) (wire source expected_worker : list nat)
    (max_wire : nat) : Prop :=
  magic header = receipt_magic /\
  version header = receipt_version /\
  header_length header = receipt_header_length /\
  wire_length header = length wire /\
  wire_header_length <= length wire /\
  length wire <= max_wire /\
  worker_digest header = expected_worker /\
  source_digest header = digest source /\
  wire_digest header = digest wire /\
  unit_identity header = unit_of wire.

Definition check (header : Header) (wire source expected_worker : list nat)
    (max_wire : nat) : bool :=
  bytes_eqb (magic header) receipt_magic &&
  (version header =? receipt_version) &&
  (header_length header =? receipt_header_length) &&
  (wire_length header =? length wire) &&
  (wire_header_length <=? length wire) &&
  (length wire <=? max_wire) &&
  bytes_eqb (worker_digest header) expected_worker &&
  bytes_eqb (source_digest header) (digest source) &&
  bytes_eqb (wire_digest header) (digest wire) &&
  bytes_eqb (unit_identity header) (unit_of wire).

(** R0: the executable check accepts exactly the valid receipts. *)
Theorem check_iff_valid : forall header wire source expected_worker max_wire,
  check header wire source expected_worker max_wire = true <->
  Valid header wire source expected_worker max_wire.
Proof.
  intros header wire source expected_worker max_wire. unfold check, Valid.
  rewrite !andb_true_iff, !bytes_eqb_iff, !Nat.eqb_eq, !Nat.leb_le. tauto.
Qed.

(** R1: a receipt built for wire bytes within the bounds is accepted against
    the same source and worker. *)
Theorem encoded_receipt_is_accepted : forall wire source worker max_wire,
  wire_header_length <= length wire -> length wire <= max_wire ->
  check (encode wire source worker) wire source worker max_wire = true.
Proof.
  intros wire source worker max_wire lower upper. apply check_iff_valid.
  unfold Valid, encode. simpl. repeat split; assumption.
Qed.

(** R2: acceptance binds the worker, the source, the wire bytes and the unit
    identity that the caller supplied. *)
Theorem accepted_receipt_binds_every_field :
  forall header wire source expected_worker max_wire,
  check header wire source expected_worker max_wire = true ->
  worker_digest header = expected_worker /\
  source_digest header = digest source /\
  wire_digest header = digest wire /\
  unit_identity header = unit_of wire /\
  wire_length header = length wire.
Proof.
  intros header wire source expected_worker max_wire accepted.
  apply check_iff_valid in accepted. unfold Valid in accepted. tauto.
Qed.

(** R3: a receipt that fails any one conjunct is refused. *)
Theorem invalid_receipt_is_refused :
  forall header wire source expected_worker max_wire,
  ~ Valid header wire source expected_worker max_wire ->
  check header wire source expected_worker max_wire = false.
Proof.
  intros header wire source expected_worker max_wire invalid.
  destruct (check header wire source expected_worker max_wire) eqn:outcome;
    [| reflexivity].
  apply check_iff_valid in outcome. contradiction.
Qed.

Theorem receipt_for_another_worker_is_refused :
  forall wire source worker other_worker max_wire,
  worker <> other_worker ->
  check (encode wire source worker) wire source other_worker max_wire = false.
Proof.
  intros wire source worker other_worker max_wire different.
  apply invalid_receipt_is_refused. unfold Valid, encode. simpl. tauto.
Qed.

Theorem receipt_for_another_source_digest_is_refused :
  forall wire source other_source worker max_wire,
  digest source <> digest other_source ->
  check (encode wire source worker) wire other_source worker max_wire = false.
Proof.
  intros wire source other_source worker max_wire different.
  apply invalid_receipt_is_refused. unfold Valid, encode. simpl. tauto.
Qed.

Theorem receipt_for_another_wire_digest_is_refused :
  forall wire other_wire source worker max_wire,
  digest wire <> digest other_wire ->
  check (encode wire source worker) other_wire source worker max_wire = false.
Proof.
  intros wire other_wire source worker max_wire different.
  apply invalid_receipt_is_refused. unfold Valid, encode. simpl. tauto.
Qed.

(** R4: wire bytes shorter than a wire header, or longer than the caller's
    bound, are refused whatever the header says. *)
Theorem wire_length_outside_bounds_is_refused :
  forall header wire source expected_worker max_wire,
  length wire < wire_header_length \/ max_wire < length wire ->
  check header wire source expected_worker max_wire = false.
Proof.
  intros header wire source expected_worker max_wire outside.
  apply invalid_receipt_is_refused. unfold Valid. lia.
Qed.

End Receipt.

Print Assumptions bytes_eqb_iff.
Print Assumptions check_iff_valid.
Print Assumptions encoded_receipt_is_accepted.
Print Assumptions accepted_receipt_binds_every_field.
Print Assumptions invalid_receipt_is_refused.
Print Assumptions receipt_for_another_worker_is_refused.
Print Assumptions receipt_for_another_source_digest_is_refused.
Print Assumptions receipt_for_another_wire_digest_is_refused.
Print Assumptions wire_length_outside_bounds_is_refused.
