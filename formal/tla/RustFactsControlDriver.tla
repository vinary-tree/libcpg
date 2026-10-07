---- MODULE RustFactsControlDriver ----
EXTENDS Naturals, TLC

(***************************************************************************
T4a2 delta over RustFactsFirstSite, RustFactsPublication, and the v2 wire
model: an iterative Built-MIR control scan may produce only a provisional
candidate. The independently observed target count must match emitted EDGE
rows, every owner gets one BODY and control ledger, and no candidate is
published before full compiler exit and supervisor validation. This finite
protocol model does not prove rustc's MIR semantics, source ancestry, OS
durability, or refinement of the Rust implementation.
***************************************************************************)

CONSTANT BodyCount
ASSUME BodyCount \in Nat

VARIABLES phase, visited, bodyRows, ledgerRows,
          observedTargets, emittedEdges, compilerSucceeded,
          identityOK, sourceOK, withinCap, wireOK, receiptOK,
          cancelled, result

vars == <<phase, visited, bodyRows, ledgerRows,
          observedTargets, emittedEdges, compilerSucceeded,
          identityOK, sourceOK, withinCap, wireOK, receiptOK,
          cancelled, result>>

ClosedScan == visited = BodyCount /\ bodyRows = BodyCount /\
              ledgerRows = BodyCount /\ observedTargets = emittedEdges
AuthorityGate == compilerSucceeded /\ identityOK /\ sourceOK /\
                 withinCap /\ wireOK /\ receiptOK /\ ~cancelled

Init ==
    /\ phase = "Scan"
    /\ visited = 0
    /\ bodyRows = 0
    /\ ledgerRows = 0
    /\ observedTargets = 0
    /\ emittedEdges = 0
    /\ compilerSucceeded = FALSE
    /\ identityOK \in BOOLEAN
    /\ sourceOK \in BOOLEAN
    /\ withinCap \in BOOLEAN
    /\ wireOK \in BOOLEAN
    /\ receiptOK \in BOOLEAN
    /\ cancelled = FALSE
    /\ result = "None"

VisitComplete(n) ==
    /\ phase = "Scan" /\ visited < BodyCount /\ n \in 0..2
    /\ visited' = visited + 1
    /\ bodyRows' = bodyRows + 1
    /\ ledgerRows' = ledgerRows + 1
    /\ observedTargets' = observedTargets + n
    /\ emittedEdges' = emittedEdges + n
    /\ UNCHANGED <<phase, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled, result>>

VisitDroppedEdge(n) ==
    /\ phase = "Scan" /\ visited < BodyCount /\ n \in 1..2
    /\ visited' = visited + 1
    /\ bodyRows' = bodyRows + 1
    /\ ledgerRows' = ledgerRows + 1
    /\ observedTargets' = observedTargets + n
    /\ emittedEdges' = emittedEdges + n - 1
    /\ UNCHANGED <<phase, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled, result>>

VisitDroppedLedger ==
    /\ phase = "Scan" /\ visited < BodyCount
    /\ visited' = visited + 1
    /\ bodyRows' = bodyRows + 1
    /\ UNCHANGED <<phase, ledgerRows, observedTargets, emittedEdges,
                   compilerSucceeded, identityOK, sourceOK, withinCap,
                   wireOK, receiptOK, cancelled, result>>

UnsupportedOwner ==
    /\ phase = "Scan"
    /\ phase' = "Incomplete"
    /\ result' = "Incomplete"
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled>>

CloseScan ==
    /\ phase = "Scan" /\ visited = BodyCount
    /\ phase' = "AwaitExit"
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled, result>>

FullCompilerSuccess ==
    /\ phase = "AwaitExit"
    /\ phase' = "Decide"
    /\ compilerSucceeded' = TRUE
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, identityOK, sourceOK, withinCap,
                   wireOK, receiptOK, cancelled, result>>

FullCompilerFailure ==
    /\ phase = "AwaitExit"
    /\ phase' = "Decide"
    /\ compilerSucceeded' = FALSE
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, identityOK, sourceOK, withinCap,
                   wireOK, receiptOK, cancelled, result>>

DecideCandidate ==
    /\ phase = "Decide"
    /\ phase' = IF ClosedScan /\ compilerSucceeded /\ identityOK /\
                    sourceOK /\ withinCap /\ wireOK /\ ~cancelled
                 THEN "Candidate" ELSE "Incomplete"
    /\ result' = IF phase' = "Candidate" THEN "None" ELSE "Incomplete"
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled>>

SupervisorDecision ==
    /\ phase = "Candidate"
    /\ phase' = IF AuthorityGate /\ ClosedScan THEN "Complete" ELSE "Incomplete"
    /\ result' = IF phase' = "Complete" THEN "Complete" ELSE "Incomplete"
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK, cancelled>>

Cancel ==
    /\ phase \in {"Scan", "AwaitExit", "Decide", "Candidate"}
    /\ phase' = "Incomplete"
    /\ cancelled' = TRUE
    /\ result' = "Incomplete"
    /\ UNCHANGED <<visited, bodyRows, ledgerRows, observedTargets,
                   emittedEdges, compilerSucceeded, identityOK, sourceOK,
                   withinCap, wireOK, receiptOK>>

Next == (\E n \in 0..2 : VisitComplete(n)) \/
        (\E n \in 1..2 : VisitDroppedEdge(n)) \/ VisitDroppedLedger \/
        UnsupportedOwner \/ CloseScan \/ FullCompilerSuccess \/
        FullCompilerFailure \/ DecideCandidate \/ SupervisorDecision \/ Cancel
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"Scan", "AwaitExit", "Decide", "Candidate",
                 "Complete", "Incomplete"}
    /\ visited \in 0..BodyCount
    /\ bodyRows \in 0..BodyCount
    /\ ledgerRows \in 0..BodyCount
    /\ observedTargets \in 0..(2 * BodyCount)
    /\ emittedEdges \in 0..observedTargets
    /\ result \in {"None", "Complete", "Incomplete"}

D0_NoProvisionalComplete == phase # "Complete" => result # "Complete"
D1_CompleteNeedsRoster == result = "Complete" => ClosedScan
D2_CompleteNeedsFullExit == result = "Complete" => compilerSucceeded
D3_CompleteNeedsIndependentGates == result = "Complete" => AuthorityGate
D4_DroppedTargetForbidsCandidate == phase = "Candidate" =>
    observedTargets = emittedEdges
D5_DroppedLedgerForbidsCandidate == phase = "Candidate" =>
    ledgerRows = BodyCount
D6_CancelForbidsComplete == cancelled => result # "Complete"
D7_IncompleteNeverComplete == phase = "Incomplete" => result = "Incomplete"

\* Executable refinement obligations: each finite invariant has a generated
\* property test and an implementation anchor. The qualification script checks
\* both directions; these checks do not by themselves prove Rust refinement.
\* PROPERTY D0 prop_d0_provisional_worker_frame_is_not_a_receipt ANCHOR worker_frame
\* PROPERTY D1 prop_d1_complete_needs_exact_owner_roster ANCHOR is_closed
\* PROPERTY D2 prop_d2_failed_full_compiler_cannot_form_first_site_candidate ANCHOR prepare_facts
\* PROPERTY D3 prop_d3_complete_needs_all_independent_gates ANCHOR may_publish
\* PROPERTY D4 prop_d4_dropped_target_forbids_candidate ANCHOR check_successors
\* PROPERTY D5 prop_d5_dropped_ledger_forbids_candidate ANCHOR is_closed
\* PROPERTY D6 prop_d6_cancelled_reservation_forbids_commit ANCHOR reserve_commit
\* PROPERTY D7 prop_d7_incomplete_worker_status_never_parses_as_wire ANCHOR parse_worker

=============================================================================
