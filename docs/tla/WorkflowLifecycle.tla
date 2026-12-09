------------------------- MODULE WorkflowLifecycle -------------------------
EXTENDS Integers, FiniteSets, TLC

CONSTANTS Runs, MaxReviewRounds, AutoResume, RegateDocs, Mutation
VARIABLES db, host, pc, pending, result, retiring, crashes, autoOK

\* retiring is the durable task_runs.retire_pending outbox, not daemon memory.

vars == <<db, host, pc, pending, result, retiring, crashes, autoOK>>
Roles == {"worker", "reviewer", "docs"}
Stages == {"working", "reviewing", "docs_updating"}
Finals == {"ready", "cancelled", "failed"}
States == {"queued", "spawning", "gate_checking", "paused",
           "needs_attention"} \cup Stages \cup Finals
Stage(role) == CASE role = "worker" -> "working"
                [] role = "reviewer" -> "reviewing"
                [] OTHER -> "docs_updating"
WithState(d, s) == [d EXCEPT !.state = s,
    !.terminal = IF @ # "" THEN @ ELSE IF s \in Finals THEN s ELSE ""]
Spawn(d, role) == [WithState(d, "spawning") EXCEPT !.role = role,
                   !.seq = @ + 1, !.event = ""]
Attention(d, from) == [WithState(d, "needs_attention") EXCEPT
                       !.pausedFrom = from, !.event = ""]
Done(d) == [WithState(d, "ready") EXCEPT !.head_sha = d.head]

Init ==
    /\ db = [r \in Runs |-> [state |-> "queued", role |-> "worker",
         rounds |-> 0, extra |-> 0, capStop |-> FALSE,
         head |-> 0, head_sha |-> -1, gated |-> -1, docsDone |-> FALSE,
         docsMoved |-> FALSE, outside |-> FALSE, event |-> "",
         pausedFrom |-> "working", answered |-> FALSE,
         resumed |-> FALSE, terminal |-> "", seq |-> 0, stageId |-> 0]]
    /\ host = [r \in Runs |-> {}]
    /\ pc = [r \in Runs |-> "scan"]
    /\ pending = [r \in Runs |-> FALSE]
    /\ result = [r \in Runs |-> ""]
    /\ retiring = [r \in Runs |-> <<>>]
    /\ crashes = 0
    /\ autoOK = TRUE

\* Tick's spawn is split at the external hc run / DB adoption boundary.
\* The host survives daemon crashes, not as daemon memory but as hc ls state.
SpawnTick(r) ==
    /\ db[r].state = "spawning"
    /\ LET role == db[r].role IN
       \/ /\ pc[r] = "scan"
          /\ pc' = [pc EXCEPT ![r] =
               IF (\E t \in host[r]: t[1] = role /\ t[2] = db[r].seq)
                  /\ Mutation # "double_spawn"
               THEN "adopt" ELSE "run"]
          /\ UNCHANGED <<db, host>>
       \/ /\ pc[r] = "run"
          /\ host' = [host EXCEPT ![r] = @ \cup {
               <<role, db[r].seq, IF Mutation = "double_spawn"
                                   THEN crashes ELSE 0>>}]
          /\ pc' = [pc EXCEPT ![r] = "adopt"]
          /\ UNCHANGED db
       \/ /\ pc[r] = "adopt"
          /\ db' = [db EXCEPT ![r] =
               [WithState(@, Stage(role)) EXCEPT !.stageId = db[r].seq]]
          /\ pc' = [pc EXCEPT ![r] = "scan"]
          /\ UNCHANGED host
    /\ UNCHANGED <<pending, result, retiring, crashes, autoOK>>

QueuedTick(r) ==
    /\ db[r].state = "queued"
    /\ db' = [db EXCEPT ![r] =
         IF \E t \in host[r]: t[1] = "worker"
         THEN [WithState(@, "working") EXCEPT !.role = "worker"]
         ELSE Spawn(@, "worker")]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

\* No event at a live stage abstracts expiration of stage_timeout_min.
StageTick(r) ==
    /\ db[r].state \in Stages
    /\ LET d == db[r]
           next ==
             CASE d.event = "question" ->
                    [WithState(d, "paused") EXCEPT !.pausedFrom = d.state,
                     !.answered = FALSE, !.event = ""]
               [] d.event = "" -> Attention(d, d.state)
               [] d.state = "working" ->
                    [WithState(d, "gate_checking") EXCEPT !.event = ""]
               [] d.state = "reviewing" /\ d.event = "fail" ->
                    LET n == d.rounds + 1 IN
                     [IF n >= MaxReviewRounds + d.extra /\ Mutation # "round_cap"
                      THEN Attention(d, "queued")
                      ELSE WithState(d, "queued") EXCEPT
                      !.rounds = n, !.event = "",
                      !.capStop = n >= MaxReviewRounds + d.extra]
               [] d.state = "reviewing" ->
                    IF d.head # d.gated /\ d.outside
                    THEN WithState(d, "gate_checking") ELSE Spawn(d, "docs")
               [] OTHER ->
                     IF d.head # d.gated /\ d.outside
                       /\ Mutation # "skip_regate"
                    THEN [WithState(d, "gate_checking") EXCEPT
                          !.docsDone = TRUE, !.event = ""]
                    ELSE Done(d)
       IN /\ db' = [db EXCEPT ![r] = next]
          /\ retiring' = [retiring EXCEPT ![r] =
               IF d.state \in {"reviewing", "docs_updating"}
                  /\ d.event \in {"pass", "fail", "report"}
               THEN <<d.role, d.stageId, 0>> ELSE <<>>]
    /\ UNCHANGED <<host, pc, pending, result, crashes, autoOK>>

RetireTick(r) ==
    /\ retiring[r] # <<>>
    /\ host' = [host EXCEPT ![r] = @ \ {retiring[r]}]
    /\ retiring' = [retiring EXCEPT ![r] = <<>>]
    /\ UNCHANGED <<db, pc, pending, result, crashes, autoOK>>

GateTick(r) ==
    /\ db[r].state = "gate_checking"
    /\ LET d == db[r] IN
       /\ db' = [db EXCEPT ![r] =
            CASE result[r] = "pass" ->
                   [IF d.docsDone THEN Done(d) ELSE Spawn(d, "reviewer")
                     EXCEPT !.gated = d.head, !.head_sha = d.head,
                            !.outside = FALSE, !.event = ""]
              [] result[r] = "fail" -> Attention(d, "gate_checking")
              [] pending[r] -> Attention(d, "gate_checking")
              [] OTHER -> d]
       /\ pending' = [pending EXCEPT ![r] = result[r] = "" /\ ~pending[r]]
       /\ result' = [result EXCEPT ![r] = ""]
    /\ UNCHANGED <<host, pc, retiring, crashes, autoOK>>

PausedTick(r) ==
    /\ db[r].state = "paused"
    /\ ((AutoResume = "answered" /\ db[r].answered)
        \/ Mutation = "unanswered")
    /\ db' = [db EXCEPT ![r] = WithState(@, @.pausedFrom)]
    /\ autoOK' = (autoOK /\ (AutoResume = "answered" /\ db[r].answered))
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes>>

MutantTick(r) ==
    /\ Mutation = "terminal_escape"
    /\ db[r].state \in Finals
    /\ db' = [db EXCEPT ![r] = WithState(@, "queued")]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

Tick(r) == IF retiring[r] # <<>> THEN RetireTick(r)
           ELSE QueuedTick(r) \/ SpawnTick(r) \/ StageTick(r) \/ GateTick(r)
                \/ PausedTick(r) \/ MutantTick(r)

Report(r, event) ==
    /\ db[r].state \in Stages
    /\ db[r].event = ""
    /\ event \in IF db[r].state = "reviewing"
                     THEN {"pass", "fail", "question"}
                     ELSE {"report", "question"}
    /\ db' = [db EXCEPT ![r].event = event]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

GateResult(r, outcome) ==
    /\ db[r].state = "gate_checking"
    /\ pending[r]
    /\ result[r] = ""
    /\ result' = [result EXCEPT ![r] = outcome]
    /\ UNCHANGED <<db, host, pc, pending, retiring, crashes, autoOK>>

HeadCommit(r, outside) ==
    /\ db[r].state \in {"reviewing", "docs_updating"}
    /\ IF db[r].state = "reviewing" THEN db[r].head = 0
       ELSE ~db[r].docsMoved
    /\ db' = [db EXCEPT ![r].head = @ + 1,
                        ![r].docsMoved = @ \/ db[r].state = "docs_updating",
                         ![r].outside = @ \/ outside]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

Answer(r) ==
    /\ db[r].state = "paused"
    /\ ~db[r].answered
    /\ db' = [db EXCEPT ![r].answered = TRUE]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

\* One explicit user override suffices to expose the review cap counterexample.
Resume(r) ==
    /\ db[r].state \in {"paused", "needs_attention"}
    /\ ~db[r].resumed
    /\ ~db[r].capStop \/ Mutation = "resume_cap"
    /\ db' = [db EXCEPT ![r] = WithState(@, @.pausedFrom),
                        ![r].resumed = TRUE]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

ResumeExtra(r) ==
    /\ db[r].state = "needs_attention"
    /\ db[r].capStop
    /\ ~db[r].resumed
    /\ db' = [db EXCEPT ![r] = WithState(@, @.pausedFrom),
                         ![r].extra = @ + 1, ![r].capStop = FALSE,
                         ![r].resumed = TRUE]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

Cancel(r) ==
    /\ db[r].state \notin Finals
    /\ db' = [db EXCEPT ![r] = WithState(@, "cancelled")]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

Crash ==
    /\ crashes < 1
    /\ crashes' = crashes + 1
    /\ pc' = [r \in Runs |-> "scan"]
    /\ pending' = [r \in Runs |-> FALSE]
    /\ result' = [r \in Runs |-> ""]
    /\ retiring' = IF Mutation = "volatile_retire"
                   THEN [r \in Runs |-> <<>>] ELSE retiring
    /\ UNCHANGED <<db, host, autoOK>>

\* Models a perpetually unavailable provider/worker slot, not a crash loop.
Stall(r) ==
    /\ Mutation = "stall"
    /\ db[r].state = "queued"
    /\ db' = [db EXCEPT ![r] = Spawn(@, "worker")]
    /\ UNCHANGED <<host, pc, pending, result, retiring, crashes, autoOK>>

Next == Crash \/ \E r \in Runs:
    (IF Mutation = "stall" THEN Stall(r) ELSE Tick(r))
    \/ (\E event \in {"report", "pass", "fail", "question"}: Report(r, event))
    \/ (\E outcome \in {"pass", "fail"}: GateResult(r, outcome))
    \/ (\E outside \in BOOLEAN: HeadCommit(r, outside))
    \/ Answer(r) \/ Resume(r) \/ ResumeExtra(r) \/ Cancel(r)
Spec == Init /\ [][Next]_vars
        /\ \A r \in Runs:
             WF_vars(IF Mutation = "stall" THEN Stall(r) ELSE Tick(r))

TypeOK ==
    /\ DOMAIN db = Runs
    /\ DOMAIN host = Runs
    /\ DOMAIN pc = Runs
    /\ DOMAIN pending = Runs
    /\ DOMAIN result = Runs
    /\ DOMAIN retiring = Runs
    /\ \A r \in Runs:
         /\ db[r].state \in States
         /\ db[r].role \in Roles
          /\ db[r].rounds \in 0..(MaxReviewRounds + 1)
          /\ db[r].extra \in 0..1
          /\ db[r].capStop \in BOOLEAN
         /\ db[r].head \in 0..2
          /\ db[r].gated \in -1..2
          /\ db[r].head_sha \in -1..2
         /\ host[r] \subseteq (Roles \X (0..12) \X (0..1))
         /\ retiring[r] \in (Roles \X (0..12) \X {0}) \cup {<<>>}
         /\ db[r].seq \in 0..12
         /\ db[r].stageId \in 0..12
         /\ pc[r] \in {"scan", "run", "adopt"}
         /\ pending[r] \in BOOLEAN
         /\ result[r] \in {"", "pass", "fail"}
         /\ db[r].terminal \in Finals \cup {""}
         /\ db[r].event \in {"", "report", "pass", "fail", "question"}
         /\ db[r].pausedFrom \in States
         /\ db[r].answered \in BOOLEAN
         /\ db[r].resumed \in BOOLEAN
         /\ db[r].docsDone \in BOOLEAN
         /\ db[r].docsMoved \in BOOLEAN
         /\ db[r].outside \in BOOLEAN
    /\ crashes \in 0..1
    /\ autoOK \in BOOLEAN
TerminalAbsorbing == \A r \in Runs:
    db[r].terminal = "" \/ db[r].state = db[r].terminal
NoDoubleSpawn == \A r \in Runs: \A role \in Roles:
    Cardinality({t \in host[r]: t[1] = role}) <= 1
AutoResumeOnlyWhenAnswered == autoOK
RegateAfterDocs == \A r \in Runs:
    db[r].docsMoved /\ db[r].outside /\ db[r].state = "ready"
    => db[r].gated = db[r].head
ReviewRoundsBounded == \A r \in Runs:
    db[r].rounds <= MaxReviewRounds + db[r].extra
RunsProgress == \A r \in Runs:
    (db[r].state \notin Finals \cup {"paused"})
    ~> (db[r].state \in Finals \cup {"paused"})
RunsProgressOrAttention == \A r \in Runs:
    LET stops == Finals \cup {"paused"} \cup
                 (IF Mutation = "attention_not_stop" THEN {} ELSE {"needs_attention"})
    IN (db[r].state \notin stops) ~> (db[r].state \in stops)
RegateOutsideAgents == \A r \in Runs:
    db[r].state = "ready" =>
        /\ db[r].head_sha = db[r].head
        /\ db[r].gated = db[r].head \/ ~db[r].outside
NoManualResume == \A r \in Runs: ~db[r].resumed
OutsideDocsOnly == \A r \in Runs: db[r].docsMoved => db[r].outside
NoRetirementCrash == crashes' = crashes \/ \A r \in Runs: retiring[r] = <<>>
=============================================================================
