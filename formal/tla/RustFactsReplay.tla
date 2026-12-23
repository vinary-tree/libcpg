---- MODULE RustFactsReplay ----
EXTENDS TLC

(***************************************************************************
An exact-byte retry after a prior rename whose directory sync failed. The
final name is already visible, but durability is unknown. Byte equality is
necessary for identity; only a successful directory sync can upgrade this
attempt to Complete. The temporary stage is removed on every terminal path.
This model abstracts filesystem fsync and crash behavior, not proves them.
***************************************************************************)

VARIABLES phase, exactBytes, finalExists, stageExists,
          directorySynced, result

vars == <<phase, exactBytes, finalExists, stageExists,
          directorySynced, result>>

Init ==
    /\ phase = "ExistingUnknown"
    /\ exactBytes \in BOOLEAN
    /\ finalExists = TRUE
    /\ stageExists = FALSE
    /\ directorySynced = FALSE
    /\ result = "None"

Stage ==
    /\ phase = "ExistingUnknown"
    /\ phase' = "Staged"
    /\ stageExists' = TRUE
    /\ UNCHANGED <<exactBytes, finalExists, directorySynced, result>>

StageFailure ==
    /\ phase = "ExistingUnknown"
    /\ phase' = "Done"
    /\ result' = "Incomplete"
    /\ UNCHANGED <<exactBytes, finalExists, stageExists, directorySynced>>

Mismatch ==
    /\ phase = "Staged" /\ ~exactBytes
    /\ phase' = "Done"
    /\ stageExists' = FALSE
    /\ result' = "Incomplete"
    /\ UNCHANGED <<exactBytes, finalExists, directorySynced>>

ExactReplay ==
    /\ phase = "Staged" /\ exactBytes
    /\ phase' = "SyncPending"
    /\ UNCHANGED <<exactBytes, finalExists, stageExists,
                   directorySynced, result>>

SyncSuccess ==
    /\ phase = "SyncPending"
    /\ phase' = "Done"
    /\ stageExists' = FALSE
    /\ directorySynced' = TRUE
    /\ result' = "Complete"
    /\ UNCHANGED <<exactBytes, finalExists>>

SyncFailure ==
    /\ phase = "SyncPending"
    /\ phase' = "Done"
    /\ stageExists' = FALSE
    /\ result' = "DurabilityUnknown"
    /\ UNCHANGED <<exactBytes, finalExists, directorySynced>>

Next == Stage \/ StageFailure \/ Mismatch \/ ExactReplay \/
        SyncSuccess \/ SyncFailure
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"ExistingUnknown", "Staged", "SyncPending", "Done"}
    /\ result \in {"None", "Incomplete", "Complete", "DurabilityUnknown"}
    /\ exactBytes \in BOOLEAN /\ finalExists \in BOOLEAN
    /\ stageExists \in BOOLEAN /\ directorySynced \in BOOLEAN

ExistingRemainsVisible == finalExists
CompleteRequiresSyncedExact == result = "Complete" =>
    directorySynced /\ exactBytes /\ ~stageExists /\ phase = "Done"
UnknownNeverClaimsSync == result = "DurabilityUnknown" =>
    ~directorySynced /\ finalExists /\ ~stageExists /\ phase = "Done"
MismatchNeverCompletes == ~exactBytes => result # "Complete"
TerminalHasNoStage == phase = "Done" => ~stageExists

=============================================================================
