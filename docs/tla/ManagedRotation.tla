------------------------- MODULE ManagedRotation --------------------------
EXTENDS Integers, FiniteSets

\* Bounded diagnosis of src/rotation.rs, not a proposed production fix.
\* StartMode = current splits the SELECT/INSERT; atomic is a diagnostic control.
CONSTANTS Deadline, StartMode, StableEnvironment,
          MUT_KILL_INTERACTIVE, MUT_SKIP_HANDOFF,
          MUT_REOPEN_ON_RECOVERY, MUT_NO_LINK_TIMEOUT

Apps == {"opencode", "claude", "codex"}
Ids == {1, 2}
Auto == 1
Active == {"pending", "requested", "handoff_ready", "spawning", "awaiting_link"}
Outcomes == {"done", "failed", "needs_attention"}
Files == {"missing", "wrong_id", "ready"}
NoIO == [id |-> 0, step |-> "idle"]
EmptyRow == [state |-> "absent", age |-> 0, handoff |-> "missing",
             newTurn |-> FALSE, verified |-> FALSE, earlyOpen |-> FALSE,
             opens |-> 0, successor |-> "absent", linked |-> FALSE]

VARIABLES source, rows, approved, blocked, io, crashed, recover
vars == <<source, rows, approved, blocked, io, crashed, recover>>
Interactive == source.app \in {"claude", "codex"}
Live == source.life = "live"
Eligible == Live /\ source.eligible /\ ~source.handedOff

Init ==
    /\ source \in {[app |-> app, life |-> "absent", eligible |-> eligible,
                    idle |-> TRUE, high |-> TRUE, handedOff |-> FALSE,
                    killed |-> FALSE] : app \in Apps, eligible \in BOOLEAN}
    /\ rows = [r \in Ids |-> EmptyRow]
    /\ approved = {}
    /\ blocked = FALSE
    /\ io = NoIO
    /\ crashed = FALSE
    /\ recover = 0

CanStart(r) ==
    /\ Eligible
    /\ rows[r].state = "absent"
    /\ r \notin approved
    /\ r = Auto => source.high
    /\ StartMode # "unchecked" =>
        \A other \in Ids:
            /\ rows[other].state \notin Active
            /\ r = Auto => rows[other].state \notin {"failed", "needs_attention"}

\* start reads busy separately from INSERT. Atomic and unchecked are controls.
CheckStart(r) ==
    /\ StartMode = "current"
    /\ CanStart(r)
    /\ approved' = approved \cup {r}
    /\ UNCHANGED <<source, rows, blocked, io, crashed, recover>>

InsertStart(r) ==
    /\ IF StartMode = "current" THEN r \in approved ELSE CanStart(r)
    /\ rows' = [rows EXCEPT ![r].state = "pending"]
    /\ approved' = approved \ {r}
    /\ UNCHANGED <<source, blocked, io, crashed, recover>>

UserOpens ==
    /\ source.life = "absent"
    /\ source' = [source EXCEPT !.life = "live"]
    /\ UNCHANGED <<rows, approved, blocked, io, crashed, recover>>

UserCloses ==
    /\ Live
    /\ source' = [source EXCEPT !.life = "closed"]
    /\ UNCHANGED <<rows, approved, blocked, io, crashed, recover>>

UserClosesSuccessor(r) ==
    /\ rows[r].successor = "live"
    /\ rows' = [rows EXCEPT ![r].successor = "closed"]
    /\ UNCHANGED <<source, approved, blocked, io, crashed, recover>>

AgentBusy ==
    /\ ~StableEnvironment /\ Live /\ source.idle
    /\ source' = [source EXCEPT !.idle = FALSE]
    /\ UNCHANGED <<rows, approved, blocked, io, crashed, recover>>

AgentIdle ==
    /\ Live
    /\ source' = [source EXCEPT !.idle = TRUE]
    /\ rows' = [r \in Ids |-> IF rows[r].state = "requested"
                                THEN [rows[r] EXCEPT !.newTurn = TRUE]
                                ELSE rows[r]]
    /\ UNCHANGED <<approved, blocked, io, crashed, recover>>

WriteHandoff(r) ==
    /\ Live /\ rows[r].state = "requested"
    /\ \E file \in (IF Interactive THEN Files ELSE {"missing", "ready"}):
        rows' = [rows EXCEPT ![r].handoff = file]
    /\ UNCHANGED <<source, approved, blocked, io, crashed, recover>>

ContextDrops ==
    /\ ~StableEnvironment /\ Interactive /\ Live /\ source.high
    /\ source' = [source EXCEPT !.high = FALSE]
    /\ UNCHANGED <<rows, approved, blocked, io, crashed, recover>>

HealthChanges ==
    /\ ~StableEnvironment
    /\ blocked' = ~blocked
    /\ UNCHANGED <<source, rows, approved, io, crashed, recover>>

LinkSuccessor(r) ==
    /\ rows[r].state = "awaiting_link" /\ rows[r].successor = "live"
    /\ rows' = [rows EXCEPT ![r].linked = TRUE]
    /\ UNCHANGED <<source, approved, blocked, io, crashed, recover>>

Clock ==
    /\ rows' = [r \in Ids |->
         IF rows[r].state \in {"requested", "awaiting_link"} /\ rows[r].age < Deadline
            THEN [rows[r] EXCEPT !.age = @ + 1]
            ELSE rows[r]]
    /\ UNCHANGED <<source, approved, blocked, io, crashed, recover>>

Crash ==
    /\ ~crashed
    /\ io' = NoIO
    /\ recover' = io.id
    /\ approved' = approved \ {Auto}
    /\ crashed' = TRUE
    /\ UNCHANGED <<source, rows, blocked>>

SetState(r, s) == rows' = [rows EXCEPT ![r].state = s, ![r].age = 0]

Pending(r) ==
    /\ rows[r].state = "pending"
    /\ IF ~Eligible THEN SetState(r, "failed")
        ELSE IF Interactive /\ r = Auto /\ ~source.high THEN SetState(r, "cancelled")
        ELSE /\ source.idle
             /\ Interactive => ~blocked
             /\ SetState(r, "requested")
    /\ UNCHANGED <<source, io>>

\* Interactive "ready" abstracts is_handoff_ready for this row's ID. OpenCode
\* uses a clean worktree and a new commit touching the task log instead.
InteractiveReady(r) == rows[r].handoff = "ready"
OpenCodeReady(r) == Live /\ rows[r].newTurn /\ source.idle /\ rows[r].handoff = "ready"
CanAccept(r) ==
    /\ InteractiveReady(r) \/ MUT_SKIP_HANDOFF
    /\ ~Live \/ (rows[r].newTurn /\ source.idle)

Requested(r) ==
    /\ rows[r].state = "requested"
    /\ IF Interactive THEN
           /\ IF CanAccept(r)
                 THEN rows' = [rows EXCEPT ![r].state = "handoff_ready",
                                           ![r].age = 0,
                                           ![r].verified = InteractiveReady(r)]
                 ELSE /\ ~Live \/ rows[r].age = Deadline
                      /\ SetState(r, "failed")
           /\ UNCHANGED <<source, io>>
       ELSE IF OpenCodeReady(r) THEN
           /\ ~blocked
           /\ source' = [source EXCEPT !.life = "closed"]
           /\ io' = [id |-> r, step |-> "run"]
           /\ rows' = [rows EXCEPT ![r].verified = TRUE]
       ELSE
           /\ ~Live \/ rows[r].age = Deadline
           /\ SetState(r, "failed")
           /\ UNCHANGED <<source, io>>

BeginInteractive(r) ==
    /\ rows[r].state = "handoff_ready"
    /\ ~blocked
    /\ SetState(r, "spawning")
    /\ io' = [id |-> r, step |-> "run"]
    /\ source' = IF MUT_KILL_INTERACTIVE /\ Live
                    THEN [source EXCEPT !.life = "closed", !.killed = TRUE]
                    ELSE source

\* The external run and the durable row update are separate crash boundaries.
RunSuccessor(r) ==
    /\ io.step = "run"
    /\ \/ /\ rows' = [rows EXCEPT ![r].opens = @ + 1,
                                 ![r].earlyOpen = @ \/ ~rows[r].verified,
                                 ![r].successor = "live", ![r].linked = FALSE]
          /\ io' = [io EXCEPT !.step = "save"]
       \/ /\ SetState(r, IF Interactive THEN "needs_attention" ELSE "failed")
          /\ io' = NoIO
    /\ UNCHANGED source

SaveSuccessor(r) ==
    /\ io.step = "save"
    /\ SetState(r, IF Interactive THEN "awaiting_link" ELSE "done")
    /\ io' = NoIO
    /\ UNCHANGED source

Recover(r) ==
    /\ recover = r
    /\ IF ~Interactive THEN SetState(r, "failed")
       ELSE IF MUT_REOPEN_ON_RECOVERY THEN SetState(r, "handoff_ready")
       ELSE SetState(r, IF rows[r].successor = "live"
                        THEN "awaiting_link" ELSE "needs_attention")
    /\ recover' = 0
    /\ UNCHANGED <<source, io>>

AwaitLink(r) ==
    /\ rows[r].state = "awaiting_link"
    /\ IF rows[r].successor # "live" THEN
           /\ SetState(r, "needs_attention")
           /\ UNCHANGED source
       ELSE IF rows[r].linked THEN
           /\ SetState(r, "done")
           /\ source' = [source EXCEPT !.handedOff = TRUE]
       ELSE
           /\ ~MUT_NO_LINK_TIMEOUT /\ rows[r].age = Deadline
           /\ SetState(r, "needs_attention")
           /\ UNCHANGED source
    /\ UNCHANGED io

Tick(r) ==
    /\ UNCHANGED <<approved, blocked, crashed>>
    /\ IF recover # 0 THEN Recover(r)
       ELSE /\ UNCHANGED recover
            /\ IF io.id = 0
                  THEN Pending(r) \/ Requested(r) \/ BeginInteractive(r) \/ AwaitLink(r)
                  ELSE /\ io.id = r
                       /\ RunSuccessor(r) \/ SaveSuccessor(r)

Next ==
    \/ UserOpens \/ UserCloses \/ AgentBusy \/ AgentIdle
    \/ ContextDrops \/ HealthChanges \/ Crash \/ Clock
    \/ \E r \in Ids:
        CheckStart(r) \/ InsertStart(r) \/ Tick(r) \/ WriteHandoff(r)
        \/ LinkSuccessor(r) \/ UserClosesSuccessor(r)

Spec == Init /\ [][Next]_vars /\ WF_vars(Clock) /\ \A r \in Ids: WF_vars(Tick(r))

\* killed abstracts either forbidden destructive operation: kill or interrupt.
NeverKillInteractive == ~(Interactive /\ source.killed)
OneRotationPerTerminal == Cardinality({r \in Ids : rows[r].state \in Active}) <= 1
SuccessorAfterHandoff == \A r \in Ids: ~rows[r].earlyOpen
NoOrphanAfterCrash == \A r \in Ids: rows[r].opens <= 1
CrashRecoveryCompletes == \A r \in Ids: (recover = r) ~> (recover # r)
RotationsFinish == \A r \in Ids: (rows[r].state \in Active) ~> (rows[r].state \in Outcomes)

\* Isolate each wait from other liveness counterexamples.
CancelledFinishes == \A r \in Ids: (rows[r].state = "cancelled") ~> (rows[r].state \in Outcomes)
PendingAdvances == \A r \in Ids: (rows[r].state = "pending") ~> (rows[r].state # "pending")
InteractiveReadyAdvances == \A r \in Ids:
    (rows[r].state = "handoff_ready") ~> (rows[r].state # "handoff_ready")
OpenCodeRequestAdvances == \A r \in Ids:
    (~Interactive /\ rows[r].state = "requested") ~> (rows[r].state # "requested")
============================================================================
