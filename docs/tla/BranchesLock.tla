--------------------------- MODULE BranchesLock ---------------------------
EXTENDS Integers

CONSTANTS Stale, MaxTime, Timeout, MUT_NO_RECHECK, MUT_NO_TOKEN
P == {"h", "w1", "w2"}
Empty == [exists |-> FALSE, owner |-> "none", mtime |-> 0]
VARIABLES now, dir, gone, pc, entered, snapshot, version, lost, recheckSafe, tokenSafe
vars == <<now, dir, gone, pc, entered, snapshot, version, lost, recheckSafe, tokenSafe>>
Fresh(p) == [exists |-> TRUE, owner |-> p, mtime |-> now]

Init ==
    /\ now = 0
    /\ dir = Empty
    /\ gone = [p \in P |-> Empty]
    /\ pc = [p \in P |-> "create"]
    /\ entered = [p \in P |-> 0]
    /\ snapshot = [p \in P |-> 0]
    /\ version = 0
    /\ lost = FALSE
    /\ recheckSafe = TRUE
    /\ tokenSafe = TRUE

Create(p) ==
    /\ pc[p] = "create"
    /\ IF ~dir.exists
          THEN /\ dir' = Fresh("none")
               /\ pc' = [pc EXCEPT ![p] = "owner"]
          ELSE /\ UNCHANGED dir
               /\ pc' = [pc EXCEPT ![p] = "age"]
    /\ UNCHANGED <<now, gone, entered, snapshot, version, lost>>

\* create_dir and writing owner are deliberately separate scheduling points.
Owner(p) ==
    /\ pc[p] = "owner"
    /\ IF dir.exists
          THEN /\ dir' = Fresh(p)
               /\ entered' = [entered EXCEPT ![p] = now]
               /\ pc' = [pc EXCEPT ![p] = "read"]
          ELSE /\ UNCHANGED <<dir, entered>>
               /\ pc' = [pc EXCEPT ![p] = "error"]
    /\ UNCHANGED <<now, gone, snapshot, version, lost>>

Age(p) ==
    /\ pc[p] = "age"
    /\ pc' = [pc EXCEPT ![p] =
         IF dir.exists /\ now - dir.mtime >= Stale THEN "rename" ELSE "wait"]
    /\ UNCHANGED <<now, dir, gone, entered, snapshot, version, lost>>

\* A stale observation can rename a replacement, including a fresh owner.
Rename(p) ==
    /\ pc[p] = "rename"
    /\ IF dir.exists
          THEN /\ gone' = [gone EXCEPT ![p] = dir]
               /\ dir' = Empty
               /\ pc' = [pc EXCEPT ![p] = "recheck"]
          ELSE /\ UNCHANGED <<dir, gone>>
               /\ pc' = [pc EXCEPT ![p] = "create"]
    /\ UNCHANGED <<now, entered, snapshot, version, lost>>

Recheck(p) ==
    /\ pc[p] = "recheck"
    /\ IF ~MUT_NO_RECHECK /\ now - gone[p].mtime < Stale
          THEN /\ pc' = [pc EXCEPT ![p] = "restoreCheck"]
               /\ UNCHANGED gone
          ELSE /\ gone' = [gone EXCEPT ![p] = Empty]
               /\ pc' = [pc EXCEPT ![p] = "create"]
    /\ UNCHANGED <<now, dir, entered, snapshot, version, lost>>

RestoreCheck(p) ==
    /\ pc[p] = "restoreCheck"
    /\ pc' = [pc EXCEPT ![p] = IF dir.exists THEN "wait" ELSE "restore"]
    /\ UNCHANGED <<now, dir, gone, entered, snapshot, version, lost>>

\* POSIX may replace an empty directory created after the existence check.
\* Windows refuses an existing destination; both outcomes are represented.
Restore(p) ==
    /\ pc[p] = "restore"
    /\ \/ /\ ~dir.exists
          /\ dir' = gone[p]
          /\ gone' = [gone EXCEPT ![p] = Empty]
       \/ /\ dir.exists
          /\ \/ /\ dir.owner = "none"
                /\ dir' = gone[p]
                /\ gone' = [gone EXCEPT ![p] = Empty]
             \/ UNCHANGED <<dir, gone>>
    /\ pc' = [pc EXCEPT ![p] = "wait"]
    /\ UNCHANGED <<now, entered, snapshot, version, lost>>

Wait(p) ==
    /\ pc[p] = "wait"
    /\ pc' = [pc EXCEPT ![p] = IF now >= Timeout THEN "timeout" ELSE "create"]
    /\ UNCHANGED <<now, dir, gone, entered, snapshot, version, lost>>

Read(p) ==
    /\ pc[p] = "read"
    /\ snapshot' = [snapshot EXCEPT ![p] = version]
    /\ pc' = [pc EXCEPT ![p] = "write"]
    /\ UNCHANGED <<now, dir, gone, entered, version, lost>>

Write(p) ==
    /\ pc[p] = "write"
    /\ lost' = (lost \/ snapshot[p] # version)
    /\ version' = version + 1
    /\ pc' = [pc EXCEPT ![p] = "drop"]
    /\ UNCHANGED <<now, dir, gone, entered, snapshot>>

Drop(p) ==
    /\ pc[p] = "drop"
    /\ dir' = IF MUT_NO_TOKEN \/ dir.owner = p THEN Empty ELSE dir
    /\ pc' = [pc EXCEPT ![p] = "done"]
    /\ UNCHANGED <<now, gone, entered, snapshot, version, lost>>

Tick ==
    /\ now < MaxTime
    /\ now' = now + 1
    /\ UNCHANGED <<dir, gone, pc, entered, snapshot, version, lost>>

Step(p) == Create(p) \/ Owner(p) \/ Age(p) \/ Rename(p) \/ Recheck(p)
           \/ RestoreCheck(p) \/ Restore(p) \/ Wait(p) \/ Read(p)
           \/ Write(p) \/ Drop(p)
Next ==
    /\ (Tick \/ \E p \in P : Step(p))
    /\ recheckSafe' =
        (recheckSafe /\ ~(\E p \in P :
            pc[p] = "recheck" /\ now - gone[p].mtime < Stale
            /\ pc'[p] = "create"))
    /\ tokenSafe' =
        (tokenSafe /\ ~(\E p \in P :
            pc[p] = "drop" /\ pc'[p] = "done"
            /\ dir.exists /\ dir.owner # p /\ ~dir'.exists))

\* Fairness actions include the monitor updates through Next.
FairNext(p) ==
    /\ WF_vars(Create(p) /\ Next) /\ WF_vars(Owner(p) /\ Next)
    /\ WF_vars(Age(p) /\ Next) /\ WF_vars(Rename(p) /\ Next)
    /\ WF_vars(Recheck(p) /\ Next) /\ WF_vars(RestoreCheck(p) /\ Next)
    /\ WF_vars(Restore(p) /\ Next) /\ WF_vars(Wait(p) /\ Next)
    /\ WF_vars(Read(p) /\ Next) /\ WF_vars(Write(p) /\ Next)
    /\ WF_vars(Drop(p) /\ Next)
Spec == Init /\ [][Next]_vars /\ WF_vars(Tick /\ Next) /\ \A p \in P : FairNext(p)

InCS(p) == pc[p] \in {"read", "write", "drop"}
MutexWhileFresh ==
    \A p, q \in P :
        (p # q /\ InCS(p) /\ InCS(q))
        => (now - entered[p] >= Stale \/ now - entered[q] >= Stale)
NoLostUpdate == ~lost
RecheckKeepsFresh == recheckSafe
DropKeepsForeign == tokenSafe
NoWriterError == \A p \in {"w1", "w2"} : pc[p] # "error"
WaitingWritersFinish ==
    \A p \in {"w1", "w2"} : <>(InCS(p) \/ pc[p] = "timeout")
WaitingWritersFinishOrError ==
    \A p \in {"w1", "w2"} : <>(InCS(p) \/ pc[p] \in {"timeout", "error"})
=============================================================================
