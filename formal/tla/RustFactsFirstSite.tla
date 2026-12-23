---- MODULE RustFactsFirstSite ----
EXTENDS Naturals, FiniteSets

(***************************************************************************
The first-site producer models one finite Built-MIR scan. A callback may
observe sites, but no row becomes authoritative before a successful full
compilation and the independent identity/capability checks. Each abstract
site is classified as Copy, Move, or excluded. Set-valued rows model the
canonical wire codec's order-independent row multiset, not rustc internals.
***************************************************************************)

CONSTANT Sites, CopySites, MoveSites, ExcludedSites
ASSUME /\ Sites # {}
       /\ IsFiniteSet(Sites)
       /\ Sites = CopySites \cup MoveSites \cup ExcludedSites
       /\ CopySites \cap MoveSites = {}
       /\ CopySites \cap ExcludedSites = {}
       /\ MoveSites \cap ExcludedSites = {}

VARIABLES phase, seen, rows, excluded, ledgers,
          compilerSucceeded, identityOK, withinCap, result

vars == <<phase, seen, rows, excluded, ledgers,
          compilerSucceeded, identityOK, withinCap, result>>

Eligible == CopySites \cup MoveSites

Init ==
  /\ phase = "Callback"
  /\ seen = {}
  /\ rows = {}
  /\ excluded = {}
  /\ ledgers = 0
  /\ compilerSucceeded = FALSE
  /\ identityOK \in BOOLEAN
  /\ withinCap \in BOOLEAN
  /\ result = "None"

Scan(s) ==
  /\ phase = "Callback" /\ s \in Sites \ seen
  /\ seen' = seen \cup {s}
  /\ rows' = IF s \in Eligible THEN rows \cup {s} ELSE rows
  /\ excluded' = IF s \in Eligible THEN excluded ELSE excluded \cup {s}
  /\ UNCHANGED <<phase, ledgers, compilerSucceeded, identityOK,
                 withinCap, result>>

FinishScan ==
  /\ phase = "Callback" /\ seen = Sites
  /\ phase' = "AwaitCompiler"
  /\ ledgers' = 1
  /\ UNCHANGED <<seen, rows, excluded, compilerSucceeded,
                 identityOK, withinCap, result>>

CompileSuccess ==
  /\ phase = "AwaitCompiler"
  /\ phase' = "Decide"
  /\ compilerSucceeded' = TRUE
  /\ UNCHANGED <<seen, rows, excluded, ledgers,
                 identityOK, withinCap, result>>

CompileFailure ==
  /\ phase = "AwaitCompiler"
  /\ phase' = "Decide"
  /\ compilerSucceeded' = FALSE
  /\ UNCHANGED <<seen, rows, excluded, ledgers,
                 identityOK, withinCap, result>>

Decide ==
  /\ phase = "Decide"
  /\ result' = IF compilerSucceeded /\ identityOK /\ withinCap /\
                   seen = Sites /\ ledgers = 1 /\ rows = Eligible
                THEN "Complete" ELSE "Incomplete"
  /\ phase' = "Done"
  /\ UNCHANGED <<seen, rows, excluded, ledgers,
                 compilerSucceeded, identityOK, withinCap>>

Next == (\E s \in Sites : Scan(s)) \/ FinishScan \/
        CompileSuccess \/ CompileFailure \/ Decide
Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ phase \in {"Callback", "AwaitCompiler", "Decide", "Done"}
  /\ seen \subseteq Sites /\ rows \subseteq Sites /\ excluded \subseteq Sites
  /\ ledgers \in 0..1
  /\ compilerSucceeded \in BOOLEAN /\ identityOK \in BOOLEAN
  /\ withinCap \in BOOLEAN
  /\ result \in {"None", "Complete", "Incomplete"}

S1_Partition == seen = rows \cup excluded /\ rows \cap excluded = {}
S2_SupportedOnly == rows \subseteq Eligible
S3_NoProvisionalComplete == phase # "Done" => result # "Complete"
S4_CompleteRequiresTerminal == result = "Complete" =>
  phase = "Done" /\ compilerSucceeded /\ identityOK /\ withinCap
S5_CompleteRequiresExactRows == result = "Complete" =>
  seen = Sites /\ rows = Eligible /\ ledgers = 1
S6_FailureForbidsComplete == phase = "Done" /\ ~compilerSucceeded =>
  result # "Complete"

=============================================================================
