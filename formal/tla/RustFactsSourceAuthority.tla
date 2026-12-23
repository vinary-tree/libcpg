---- MODULE RustFactsSourceAuthority ----
EXTENDS TLC, Naturals

(***************************************************************************
One direct source unit. This is an admission/refinement model, not a model
of rustc internals. The live path may change A -> B -> A; only an owned
snapshot may supply compiler bytes. Equality alone cannot prove authority.
All policy inputs vary independently, including inconsistent observations.
***************************************************************************)

Bytes == {"A", "B"}
Phases == {"Ready", "Snapped", "Read", "Checked", "Prepared", "Rejected"}

VARIABLES phase, live, snapshot, compilerBytes, sourceMapBytes,
          mutations, ownedLoader, compilerOK, modeOK, compilationOK

vars == <<phase, live, snapshot, compilerBytes, sourceMapBytes,
          mutations, ownedLoader, compilerOK, modeOK, compilationOK>>

Init ==
    /\ phase = "Ready"
    /\ live \in Bytes
    /\ snapshot = "None"
    /\ compilerBytes = "None"
    /\ sourceMapBytes = "None"
    /\ mutations = 0
    /\ ownedLoader \in BOOLEAN
    /\ compilerOK \in BOOLEAN
    /\ modeOK \in BOOLEAN
    /\ compilationOK \in BOOLEAN

Mutate ==
    /\ phase \in {"Ready", "Snapped", "Read", "Checked"}
    /\ mutations < 2
    /\ live' = IF live = "A" THEN "B" ELSE "A"
    /\ mutations' = mutations + 1
    /\ UNCHANGED <<phase, snapshot, compilerBytes, sourceMapBytes,
                   ownedLoader, compilerOK, modeOK, compilationOK>>

TakeSnapshot ==
    /\ phase = "Ready"
    /\ snapshot' = live
    /\ phase' = "Snapped"
    /\ UNCHANGED <<live, compilerBytes, sourceMapBytes, mutations,
                   ownedLoader, compilerOK, modeOK, compilationOK>>

CompilerRead ==
    /\ phase = "Snapped"
    /\ compilerBytes' = IF ownedLoader THEN snapshot ELSE live
    /\ phase' = "Read"
    /\ UNCHANGED <<live, snapshot, sourceMapBytes, mutations,
                   ownedLoader, compilerOK, modeOK, compilationOK>>

ObserveSourceMap ==
    /\ phase = "Read"
    /\ sourceMapBytes' \in Bytes
    /\ phase' = "Checked"
    /\ UNCHANGED <<live, snapshot, compilerBytes, mutations,
                   ownedLoader, compilerOK, modeOK, compilationOK>>

Finish ==
    /\ phase = "Checked"
    /\ phase' = IF ownedLoader /\ compilerOK /\ modeOK /\
                  compilationOK /\ compilerBytes = snapshot /\
                  sourceMapBytes = snapshot
                  THEN "Prepared" ELSE "Rejected"
    /\ UNCHANGED <<live, snapshot, compilerBytes, sourceMapBytes,
                   mutations, ownedLoader, compilerOK, modeOK, compilationOK>>

Next == Mutate \/ TakeSnapshot \/ CompilerRead \/ ObserveSourceMap \/ Finish
Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in Phases
    /\ live \in Bytes
    /\ snapshot \in Bytes \cup {"None"}
    /\ compilerBytes \in Bytes \cup {"None"}
    /\ sourceMapBytes \in Bytes \cup {"None"}
    /\ mutations \in 0..2

PreparedRequiresOwnedRead == phase = "Prepared" => ownedLoader
PreparedRequiresEqualBytes == phase = "Prepared" =>
    compilerBytes = snapshot /\ sourceMapBytes = snapshot
PreparedRequiresAllGates == phase = "Prepared" =>
    compilerOK /\ modeOK /\ compilationOK
SnapshotIsNotPath == phase \in {"Snapped", "Read", "Checked", "Prepared"} =>
    snapshot \in Bytes
PathRestorationCannotGrantAuthority ==
    phase = "Prepared" => ownedLoader

=============================================================================
