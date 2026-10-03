---- MODULE RustFactsLocalProfile ----
EXTENDS TLC

(***************************************************************************
This is the admission decision for one host-specific rustc development
profile, not a model of rustc or systemd. Every Boolean input is varied
independently, including inconsistent failure observations, so the model
checks that no single success signal can override another failed gate.
***************************************************************************)

Phases == {"Ready", "PreflightPassed", "IdentityPassed", "Executed",
           "Admitted", "Rejected"}

VARIABLES phase, memoryOK, rootDiskOK, tempDiskOK, compilerOK, sourceOK,
          serviceOK, captureOK, overflowed, cancelled, childrenGone,
          evidenceOK

vars == <<phase, memoryOK, rootDiskOK, tempDiskOK, compilerOK, sourceOK,
          serviceOK, captureOK, overflowed, cancelled, childrenGone,
          evidenceOK>>

ReservesOK == memoryOK /\ rootDiskOK /\ tempDiskOK
IdentityOK == compilerOK /\ sourceOK
ExecutionOK == serviceOK /\ captureOK /\ ~overflowed /\ ~cancelled
CleanupOK == childrenGone
AdmissionOK == ReservesOK /\ IdentityOK /\ ExecutionOK /\
               CleanupOK /\ evidenceOK

Init ==
    /\ phase = "Ready"
    /\ memoryOK \in BOOLEAN
    /\ rootDiskOK \in BOOLEAN
    /\ tempDiskOK \in BOOLEAN
    /\ compilerOK \in BOOLEAN
    /\ sourceOK \in BOOLEAN
    /\ serviceOK \in BOOLEAN
    /\ captureOK \in BOOLEAN
    /\ overflowed \in BOOLEAN
    /\ cancelled \in BOOLEAN
    /\ childrenGone \in BOOLEAN
    /\ evidenceOK \in BOOLEAN

Inputs == <<memoryOK, rootDiskOK, tempDiskOK, compilerOK, sourceOK,
            serviceOK, captureOK, overflowed, cancelled, childrenGone,
            evidenceOK>>

Preflight ==
    /\ phase = "Ready"
    /\ phase' = IF ReservesOK THEN "PreflightPassed" ELSE "Rejected"
    /\ UNCHANGED Inputs

CheckIdentity ==
    /\ phase = "PreflightPassed"
    /\ phase' = IF IdentityOK THEN "IdentityPassed" ELSE "Rejected"
    /\ UNCHANGED Inputs

Execute ==
    /\ phase = "IdentityPassed"
    /\ phase' = "Executed"
    /\ UNCHANGED Inputs

Finalize ==
    /\ phase = "Executed"
    /\ phase' = IF ExecutionOK /\ CleanupOK /\ evidenceOK
                 THEN "Admitted" ELSE "Rejected"
    /\ UNCHANGED Inputs

Next == Preflight \/ CheckIdentity \/ Execute \/ Finalize
Spec == Init /\ [][Next]_vars /\ WF_vars(Preflight) /\
        WF_vars(CheckIdentity) /\ WF_vars(Execute) /\ WF_vars(Finalize)

TypeOK == phase \in Phases
AdmittedRequiresReserves == phase = "Admitted" => ReservesOK
AdmittedRequiresIdentity == phase = "Admitted" => IdentityOK
AdmittedRequiresServiceAndCapture ==
    phase = "Admitted" => serviceOK /\ captureOK
AdmittedExcludesOverflowAndCancel ==
    phase = "Admitted" => ~overflowed /\ ~cancelled
AdmittedRequiresCleanupAndEvidence ==
    phase = "Admitted" => childrenGone /\ evidenceOK
AdmittedExactlyWhenAllGatesPass ==
    phase \in {"Admitted", "Rejected"} =>
      (phase = "Admitted" <=> AdmissionOK)

EventuallyTerminal == <> (phase \in {"Admitted", "Rejected"})

=============================================================================
