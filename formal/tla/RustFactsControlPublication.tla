---- MODULE RustFactsControlPublication ----
EXTENDS TLC

(***************************************************************************
Bounded safety abstraction of one v2 wire encode/decode attempt. The seven
immutable Booleans model independent validation outcomes. A Complete result
is visible only after every gate succeeds and a final COMMIT is sealed.
This does not model rustc completion, producer authenticity, filesystem
publication, or crash durability; those are separate driver obligations.
***************************************************************************)

VARIABLES phase, schemaOK, domainsOK, identityOK, closureOK,
          ledgersOK, capsOK, digestOK, commitFinal, returnedComplete

vars == <<phase, schemaOK, domainsOK, identityOK, closureOK,
          ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

AllGates == schemaOK /\ domainsOK /\ identityOK /\ closureOK /\
            ledgersOK /\ capsOK /\ digestOK

Init ==
    /\ phase = "Preflight"
    /\ schemaOK \in BOOLEAN
    /\ domainsOK \in BOOLEAN
    /\ identityOK \in BOOLEAN
    /\ closureOK \in BOOLEAN
    /\ ledgersOK \in BOOLEAN
    /\ capsOK \in BOOLEAN
    /\ digestOK \in BOOLEAN
    /\ commitFinal = FALSE
    /\ returnedComplete = FALSE

PreflightPass ==
    /\ phase = "Preflight"
    /\ schemaOK /\ identityOK /\ capsOK
    /\ phase' = "Rows"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

PreflightReject ==
    /\ phase = "Preflight"
    /\ ~(schemaOK /\ identityOK /\ capsOK)
    /\ phase' = "Rejected"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

RowsPass ==
    /\ phase = "Rows"
    /\ domainsOK /\ closureOK /\ ledgersOK
    /\ phase' = "CommitReady"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

RowsReject ==
    /\ phase = "Rows"
    /\ ~(domainsOK /\ closureOK /\ ledgersOK)
    /\ phase' = "Rejected"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

SealCommit ==
    /\ phase = "CommitReady"
    /\ digestOK
    /\ phase' = "Sealed"
    /\ commitFinal' = TRUE
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, returnedComplete>>

DigestReject ==
    /\ phase = "CommitReady"
    /\ ~digestOK
    /\ phase' = "Rejected"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

ReturnComplete ==
    /\ phase = "Sealed"
    /\ commitFinal /\ AllGates
    /\ phase' = "Complete"
    /\ returnedComplete' = TRUE
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal>>

Abort ==
    /\ phase \in {"Preflight", "Rows", "CommitReady", "Sealed"}
    /\ phase' = "Rejected"
    /\ UNCHANGED <<schemaOK, domainsOK, identityOK, closureOK,
                   ledgersOK, capsOK, digestOK, commitFinal, returnedComplete>>

Next == PreflightPass \/ PreflightReject \/ RowsPass \/ RowsReject \/
        SealCommit \/ DigestReject \/ ReturnComplete \/ Abort
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"Preflight", "Rows", "CommitReady", "Sealed",
                 "Complete", "Rejected"}
    /\ commitFinal \in BOOLEAN
    /\ returnedComplete \in BOOLEAN

(** PROPERTY C9 prop_c9_fail_closed_partial ANCHOR encode *)
CompleteRequiresAllGates == returnedComplete => AllGates
CompleteRequiresFinalCommit == returnedComplete => commitFinal
PartialNeverComplete == phase # "Complete" => ~returnedComplete
RejectedNeverComplete == phase = "Rejected" => ~returnedComplete
FinalCommitOnlyAfterValidation == commitFinal => phase \in {"Sealed", "Complete", "Rejected"}

=============================================================================
