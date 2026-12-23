---- MODULE RustFactsPublication ----
EXTENDS TLC

(***************************************************************************
This is the task-owned publication protocol, not a model of rustc, the OS,
or a filesystem's crash durability. A single atomic no-clobber rename is
the visibility linearization point. A staged file is never a Complete file.
Cancellation is accepted only before CommitReserved; reservation may still
fail without making a final file visible. Thus cancellation cutoff and
filesystem visibility are separate linearization points.
The immutable worker observations are checked again at publication.
***************************************************************************)

VARIABLES phase, fullCompile, wireValid, sourceEqual, withinCaps,
          childReaped, notCancelled, stageExists, finalExists, result

vars == <<phase, fullCompile, wireValid, sourceEqual, withinCaps,
          childReaped, notCancelled, stageExists, finalExists, result>>

ReadyGate == fullCompile /\ wireValid /\ sourceEqual /\ withinCaps /\
             childReaped /\ notCancelled

Init ==
    /\ phase = "Running"
    /\ fullCompile = FALSE
    /\ wireValid \in BOOLEAN
    /\ sourceEqual \in BOOLEAN
    /\ withinCaps \in BOOLEAN
    /\ childReaped = FALSE
    /\ notCancelled = TRUE
    /\ stageExists = FALSE
    /\ finalExists = FALSE
    /\ result = "None"

WorkerSuccess ==
    /\ phase = "Running"
    /\ phase' = "Validated"
    /\ fullCompile' = TRUE
    /\ childReaped' = TRUE
    /\ UNCHANGED <<wireValid, sourceEqual, withinCaps, notCancelled,
                   stageExists, finalExists, result>>

WorkerFailure ==
    /\ phase = "Running"
    /\ phase' = "Incomplete"
    /\ childReaped' = TRUE
    /\ result' = "Incomplete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   notCancelled, stageExists, finalExists>>

Validate ==
    /\ phase = "Validated"
    /\ phase' = IF ReadyGate THEN "Staging" ELSE "Incomplete"
    /\ result' = IF ReadyGate THEN "None" ELSE "Incomplete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists>>

Stage ==
    /\ phase = "Staging" /\ ReadyGate
    /\ phase' = "Ready"
    /\ stageExists' = TRUE
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, finalExists, result>>

StageFailure ==
    /\ phase = "Staging"
    /\ phase' = "Incomplete"
    /\ result' = "Incomplete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists>>

Cancel ==
    /\ phase \in {"Running", "Validated", "Staging", "Ready"}
    /\ phase' = "Incomplete"
    /\ notCancelled' = FALSE
    /\ result' = "Incomplete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, stageExists, finalExists>>

AtomicRename ==
    /\ phase = "CommitReserved" /\ ReadyGate /\ stageExists
    /\ phase' = "Renamed"
    /\ stageExists' = FALSE
    /\ finalExists' = TRUE
    /\ result' = "None"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled>>

DirectorySync ==
    /\ phase = "Renamed"
    /\ phase' = "Done"
    /\ result' = "Complete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists>>

SyncFailureOrCrash ==
    /\ phase = "Renamed"
    /\ phase' = "Done"
    /\ result' = "DurabilityUnknown"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists>>

PublishFailure ==
    /\ phase = "CommitReserved"
    /\ phase' = "Incomplete"
    /\ result' = "Incomplete"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists>>

ReserveCommit ==
    /\ phase = "Ready" /\ ReadyGate /\ stageExists
    /\ phase' = "CommitReserved"
    /\ UNCHANGED <<fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, stageExists, finalExists, result>>

Cleanup ==
    /\ phase = "Incomplete" /\ stageExists
    /\ stageExists' = FALSE
    /\ UNCHANGED <<phase, fullCompile, wireValid, sourceEqual, withinCaps,
                   childReaped, notCancelled, finalExists, result>>

Next == WorkerSuccess \/ WorkerFailure \/ Validate \/ Stage \/
        StageFailure \/ Cancel \/ ReserveCommit \/ AtomicRename \/ DirectorySync \/
        SyncFailureOrCrash \/ PublishFailure \/ Cleanup
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"Running", "Validated", "Staging", "Ready", "CommitReserved", "Renamed",
                 "Incomplete", "Done"}
    /\ result \in {"None", "Incomplete", "Complete", "DurabilityUnknown"}
    /\ stageExists \in BOOLEAN /\ finalExists \in BOOLEAN

CompleteRequiresAllGates == result = "Complete" => ReadyGate
CompleteIsTerminal == result = "Complete" =>
    phase = "Done" /\ finalExists /\ ~stageExists
NoProvisionalVisibility ==
    phase \in {"Running", "Validated", "Staging", "Ready", "CommitReserved", "Incomplete"}
    => ~finalExists
NoIncompleteComplete == result = "Incomplete" => ~finalExists
UnknownRequiresVisibleRename == result = "DurabilityUnknown" =>
    phase = "Done" /\ finalExists /\ ~stageExists

=============================================================================
