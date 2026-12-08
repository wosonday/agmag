------------------------- MODULE BranchesFileLock -------------------------
EXTENDS Integers, FiniteSets

CONSTANTS TIMEOUTS, MUT_NO_IDENTITY_CHECK, MUT_NO_CRASH_RELEASE
Procs == {"h", "w1", "w2"}
Files == {0, 1}
Waiting == {"waiting", "opened"}
Terminal == {"done", "crashed", "timeout"}
VARIABLES pc, holder, pathFile, heldFile, locks, content, snapshot,
          written, lost, holderCrashed
vars == <<pc, holder, pathFile, heldFile, locks, content, snapshot,
          written, lost, holderCrashed>>

Init ==
    /\ pc = [p \in Procs |-> "idle"]
    /\ holder = "none"
    /\ pathFile = 0
    /\ heldFile = [p \in Procs |-> -1]
    /\ locks = {}
    /\ content = 0
    /\ snapshot = [p \in Procs |-> -1]
    /\ written = {}
    /\ lost = FALSE
    /\ holderCrashed = FALSE

Start(p) ==
    /\ pc[p] = "idle"
    /\ pc' = [pc EXCEPT ![p] = "waiting"]
    /\ UNCHANGED <<holder, pathFile, heldFile, locks, content, snapshot,
                    written, lost, holderCrashed>>

Open(p) ==
    /\ pc[p] = "waiting"
    /\ heldFile' = [heldFile EXCEPT ![p] = pathFile]
    /\ pc' = [pc EXCEPT ![p] = "opened"]
    /\ UNCHANGED <<holder, pathFile, locks, content, snapshot,
                    written, lost, holderCrashed>>

\* Kernel exclusion is per file identity, not per pathname.
TryLock(p) ==
    /\ pc[p] = "opened"
    /\ \A q \in locks : heldFile[q] # heldFile[p]
    /\ locks' = locks \cup {p}
    /\ holder' = p
    /\ pc' = [pc EXCEPT ![p] = "locked"]
    /\ UNCHANGED <<pathFile, heldFile, content, snapshot,
                    written, lost, holderCrashed>>

OtherHolder(p) ==
    IF locks \ {p} = {} THEN "none" ELSE CHOOSE q \in locks \ {p} : TRUE

IdentityCheck(p) ==
    /\ pc[p] = "locked"
    /\ IF MUT_NO_IDENTITY_CHECK \/ heldFile[p] = pathFile
          THEN /\ pc' = [pc EXCEPT ![p] = "cs"]
               /\ UNCHANGED <<locks, holder>>
          ELSE /\ pc' = [pc EXCEPT ![p] = "waiting"]
               /\ locks' = locks \ {p}
               /\ holder' = OtherHolder(p)
    /\ UNCHANGED <<pathFile, heldFile, content, snapshot,
                    written, lost, holderCrashed>>

Read(p) ==
    /\ pc[p] = "cs" /\ snapshot[p] = -1
    /\ snapshot' = [snapshot EXCEPT ![p] = content]
    /\ UNCHANGED <<pc, holder, pathFile, heldFile, locks, content,
                    written, lost, holderCrashed>>

Write(p) ==
    /\ pc[p] = "cs" /\ snapshot[p] # -1 /\ p \notin written
    /\ lost' = (lost \/ snapshot[p] # content)
    /\ content' = content + 1
    /\ written' = written \cup {p}
    /\ UNCHANGED <<pc, holder, pathFile, heldFile, locks, snapshot, holderCrashed>>

Release(p) ==
    /\ pc[p] = "cs" /\ p \in written
    /\ pc' = [pc EXCEPT ![p] = "done"]
    /\ locks' = locks \ {p}
    /\ holder' = OtherHolder(p)
    /\ UNCHANGED <<pathFile, heldFile, content, snapshot,
                    written, lost, holderCrashed>>

Crash(p) ==
    /\ pc[p] \notin Terminal
    /\ pc' = [pc EXCEPT ![p] = "crashed"]
    /\ holderCrashed' = (holderCrashed \/ p \in locks)
    /\ IF MUT_NO_CRASH_RELEASE
          THEN UNCHANGED <<locks, holder>>
          ELSE /\ locks' = locks \ {p}
               /\ holder' = IF holder = p THEN OtherHolder(p) ELSE holder
    /\ UNCHANGED <<pathFile, heldFile, content, snapshot, written, lost>>

Timeout(p) ==
    /\ TIMEOUTS /\ pc[p] \in Waiting
    /\ pc' = [pc EXCEPT ![p] = "timeout"]
    /\ UNCHANGED <<holder, pathFile, heldFile, locks, content, snapshot,
                    written, lost, holderCrashed>>

\* One fresh identity suffices to expose the open/replace/lock race.
\* Replacing a held file is unsupported, even before IdentityCheck.
Replace ==
    /\ pathFile = 0 /\ locks = {}
    /\ pathFile' = 1
    /\ UNCHANGED <<pc, holder, heldFile, locks, content, snapshot,
                    written, lost, holderCrashed>>

Step(p) == Start(p) \/ Open(p) \/ TryLock(p) \/ IdentityCheck(p)
           \/ Read(p) \/ Write(p) \/ Release(p) \/ Timeout(p)
Next == Replace \/ \E p \in Procs : Step(p) \/ Crash(p)
Fair(p) ==
    /\ WF_vars(Start(p)) /\ WF_vars(Open(p)) /\ WF_vars(TryLock(p))
    /\ WF_vars(IdentityCheck(p)) /\ WF_vars(Read(p)) /\ WF_vars(Write(p))
    /\ WF_vars(Release(p)) /\ WF_vars(Timeout(p))
Spec == Init /\ [][Next]_vars /\ WF_vars(Replace) /\ \A p \in Procs : Fair(p)

TypeOK ==
    /\ pc \in [Procs -> ({"idle", "waiting", "opened", "locked", "cs"} \cup Terminal)]
    /\ holder \in Procs \cup {"none"}
    /\ pathFile \in Files /\ heldFile \in [Procs -> Files \cup {-1}]
    /\ locks \subseteq Procs /\ written \subseteq Procs
    /\ content \in 0..3 /\ snapshot \in [Procs -> -1..3]
    /\ lost \in BOOLEAN /\ holderCrashed \in BOOLEAN
    /\ (holder = "none") = (locks = {})
    /\ (holder # "none" => holder \in locks)
Mutex == Cardinality({p \in Procs : pc[p] = "cs"}) <= 1
NoLostUpdate == ~lost
WaitingWritersFinish ==
    \A p \in Procs : (pc[p] \in Waiting) ~> (pc[p] \in Terminal)
\* With timeouts disabled, every surviving waiter after a holder crash
\* reaches CS (or has already finished). A waiter may itself crash.
CrashFreesLock ==
    \A p \in Procs :
        (holderCrashed /\ pc[p] \in Waiting)
        ~> (pc[p] \in {"cs", "done", "crashed"})
=============================================================================
