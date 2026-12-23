---- MODULE RustFactsStructural ----
EXTENDS Naturals, TLC

(***************************************************************************
This is the structural-producer admission protocol, not a model of rustc.
Each bounded HIR body owner is inventoried exactly once. An eligible direct
Rvalue::Use has no SITE producer in T3a3, hence it forbids a Complete result.
Compiler success is observed only after the inventory, never inferred from
the provisional callback. Identity and cap checks are independent gates.
***************************************************************************)

CONSTANT BodyCount
ASSUME BodyCount \in Nat

VARIABLES phase, visited, eligible, excluded, ledgers,
          compilerSucceeded, identityOK, withinCap, result

vars == <<phase, visited, eligible, excluded, ledgers,
          compilerSucceeded, identityOK, withinCap, result>>

Init ==
    /\ phase = "Scan"
    /\ visited = 0
    /\ eligible = 0
    /\ excluded = 0
    /\ ledgers = 0
    /\ compilerSucceeded = FALSE
    /\ identityOK \in BOOLEAN
    /\ withinCap \in BOOLEAN
    /\ result = "None"

ScanEligible ==
    /\ phase = "Scan" /\ visited < BodyCount
    /\ visited' = visited + 1
    /\ ledgers' = ledgers + 1
    /\ eligible' = eligible + 1
    /\ UNCHANGED <<phase, excluded, compilerSucceeded, identityOK,
                   withinCap, result>>

ScanExcluded ==
    /\ phase = "Scan" /\ visited < BodyCount
    /\ visited' = visited + 1
    /\ ledgers' = ledgers + 1
    /\ excluded' = excluded + 1
    /\ UNCHANGED <<phase, eligible, compilerSucceeded, identityOK,
                   withinCap, result>>

ScanNoUse ==
    /\ phase = "Scan" /\ visited < BodyCount
    /\ visited' = visited + 1
    /\ ledgers' = ledgers + 1
    /\ UNCHANGED <<phase, eligible, excluded, compilerSucceeded,
                   identityOK, withinCap, result>>

CompileSuccess ==
    /\ phase = "Scan" /\ visited = BodyCount
    /\ phase' = "Decide"
    /\ compilerSucceeded' = TRUE
    /\ UNCHANGED <<visited, eligible, excluded, ledgers,
                   identityOK, withinCap, result>>

CompileFailure ==
    /\ phase = "Scan" /\ visited = BodyCount
    /\ phase' = "Decide"
    /\ compilerSucceeded' = FALSE
    /\ UNCHANGED <<visited, eligible, excluded, ledgers,
                   identityOK, withinCap, result>>

Decide ==
    /\ phase = "Decide"
    /\ result' = IF compilerSucceeded /\ identityOK /\ withinCap /\
                    visited = BodyCount /\ ledgers = BodyCount /\ eligible = 0
                 THEN "Complete" ELSE "Incomplete"
    /\ phase' = "Done"
    /\ UNCHANGED <<visited, eligible, excluded, ledgers,
                   compilerSucceeded, identityOK, withinCap>>

Next == ScanEligible \/ ScanExcluded \/ ScanNoUse \/
        CompileSuccess \/ CompileFailure \/ Decide
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"Scan", "Decide", "Done"}
    /\ visited \in 0..BodyCount
    /\ ledgers \in 0..BodyCount
    /\ eligible \in 0..BodyCount
    /\ excluded \in 0..BodyCount
    /\ result \in {"None", "Complete", "Incomplete"}

CompleteRequiresTerminalSuccess == result = "Complete" =>
    phase = "Done" /\ compilerSucceeded
CompleteRequiresExhaustiveZero == result = "Complete" =>
    visited = BodyCount /\ ledgers = BodyCount /\ eligible = 0
CompleteRequiresIdentityAndCap == result = "Complete" =>
    identityOK /\ withinCap
NoProvisionalComplete == phase # "Done" => result # "Complete"

=============================================================================
