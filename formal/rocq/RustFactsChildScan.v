From Stdlib Require Import Lists.List Arith.PeanoNat Lia.
Import ListNotations.

(** Before and after it runs a worker, the driver's supervisor lists the
    child processes of its own process by reading, for every thread (task)
    of the process, the kernel's list of that thread's children. The lists
    are read one thread at a time, so they form a consistent snapshot only
    if no thread exits during the pass: the children of an exiting thread
    are re-parented to another thread of the process, possibly one whose
    list was already read.

    One pass therefore has three outcomes: a stable list, the observation
    that a thread exited during the pass, or an unrelated failure. The
    supervisor repeats the pass a bounded number of times. This model
    states what it may conclude.

    PROPERTY Q0 prop_q0_children_come_only_from_a_stable_scan ANCHOR retry_unstable_scan
    PROPERTY Q1 prop_q1_scans_that_never_stabilise_are_refused ANCHOR retry_unstable_scan
    PROPERTY Q2 prop_q2_a_failed_scan_is_refused_at_once ANCHOR retry_unstable_scan *)

Inductive Scan :=
| Stable (children : list nat)
| TaskExited
| Failed.

(** [retry fuel scans] consumes at most [fuel] passes, in order. *)
Fixpoint retry (fuel : nat) (scans : list Scan) : option (list nat) :=
  match fuel, scans with
  | S remaining, Stable children :: _ => Some children
  | S remaining, TaskExited :: later => retry remaining later
  | _, _ => None
  end.

(** Q0: a returned child list is the result of a stable pass within the
    bound, and every pass before it was abandoned because a thread exited.
    No list read during an unstable pass is ever returned. *)
Theorem children_come_only_from_a_stable_scan :
  forall fuel scans children,
  retry fuel scans = Some children ->
  exists position,
    position < fuel /\
    nth_error scans position = Some (Stable children) /\
    forall earlier, earlier < position -> nth_error scans earlier = Some TaskExited.
Proof.
  induction fuel as [| remaining hypothesis]; intros scans children returned.
  - destruct scans; discriminate returned.
  - destruct scans as [| [found | |] later]; simpl in returned; try discriminate returned.
    + injection returned as same. subst found. exists 0. split; [lia |]. split; [reflexivity |].
      intros earlier before. lia.
    + apply hypothesis in returned. destruct returned as (position & bounded & stable & before).
      exists (S position). split; [lia |]. split; [exact stable |].
      intros earlier smaller. destruct earlier as [| previous]; [reflexivity |].
      simpl. apply before. lia.
Qed.

(** Q1: when no pass within the bound is stable, nothing is concluded. *)
Theorem scans_that_never_stabilise_are_refused :
  forall fuel scans,
  Forall (fun scan => scan = TaskExited) scans -> retry fuel scans = None.
Proof.
  induction fuel as [| remaining hypothesis]; intros scans unstable.
  - destruct scans; reflexivity.
  - destruct scans as [| scan later]; [reflexivity |].
    inversion unstable as [| first rest is_exit others]. subst. simpl.
    apply hypothesis. exact others.
Qed.

Corollary the_bound_is_never_exceeded :
  forall fuel scans children,
  retry fuel (repeat TaskExited fuel ++ Stable children :: scans) = None.
Proof.
  induction fuel as [| remaining hypothesis]; intros scans children.
  - reflexivity.
  - simpl. apply hypothesis.
Qed.

(** Q2: a pass that fails for any other reason ends the attempt; later
    passes are not consulted. *)
Theorem a_failed_scan_is_refused_at_once :
  forall exits fuel later,
  retry fuel (repeat TaskExited exits ++ Failed :: later) = None.
Proof.
  induction exits as [| fewer hypothesis]; intros fuel later.
  - destruct fuel; reflexivity.
  - destruct fuel as [| remaining]; [reflexivity |]. simpl. apply hypothesis.
Qed.

Print Assumptions children_come_only_from_a_stable_scan.
Print Assumptions scans_that_never_stabilise_are_refused.
Print Assumptions the_bound_is_never_exceeded.
Print Assumptions a_failed_scan_is_refused_at_once.
