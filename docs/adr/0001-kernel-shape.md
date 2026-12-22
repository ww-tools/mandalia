# 0001 Kernel shape: a pure state machine, one writer, async only at the network edge

## Context

The spec fixes the components (`03-architecture.md` section 2) and leaves their inner
shape open. The lessons that matter most here are L1 (one owner of state), L2 (reconcile,
do not patch cases), L5 (explicit idempotency) and invariant 8 (a restart at any point
converges). B25 wants every tick replayable from its recorded inputs.

## Decision

1. **`domain` (folder `crates/core`) holds the whole work engine as a pure state
   machine.** One `State` value, one `Command` enum for everything that can happen to it
   (an API command, a runner message, the result of an effect, a usage reading, a tick),
   and one function `apply(&mut State, Command, Time) -> Reply`. It reads no clock, does
   no I/O and draws no random number; ids come from counters inside `State`. Scheduling,
   escalation, failure sorting, the merge queue and the invariants are functions in this
   crate.
2. **`store` persists what `apply` changed.** `State` records which entities a command
   touched, the audit events it produced and the effects it queued. The engine drains
   that into one SQLite transaction per command: upserted entity rows, appended `events`
   rows, inserted `outbox` rows. Tables are per entity with indexed key columns and a
   versioned JSON body (L12); state is never rebuilt from events (B4). On start the
   engine loads `State` from the tables. If a transaction fails, the in-memory state is
   thrown away and reloaded, so memory never runs ahead of the disk.
3. **`engine` is the loop around it**: the tick phases with one failure boundary each
   (L4), the outbox executor that calls adapters with timeouts and feeds each result back
   as a `Command::EffectDone` (applied exactly once, keyed by effect id), the replay ring
   buffer (every applied command with its time), and incident recording.
4. **Threads in the kernel, async only at the network edge.** Kernel logic is
   synchronous and the engine sits behind one mutex. All HTTP, in both directions, goes
   through the `wire` crate, which alone depends on an async runtime and offers blocking
   functions to everyone else. Which crates `wire` is built on is decided in ADR 0006
   (this point first named `tiny_http` and `ureq`; ADR 0006 replaced them).
5. **Runner work is a typed assignment and a typed report.** A runner never decides
   anything the kernel should: for `verify` and for the merge candidate it follows a
   small pure driver from `domain` (which gate to run next, on which tree) and reports
   the raw facts; `domain` classifies them (flaky, base broken, work). The simulation's
   fake runner and the real runner use the same driver.
6. **The merge is a compare-and-swap of the main branch** from the base the candidate
   was built on to the candidate commit, on every forge. "Base moved" is the swap
   failing. Main therefore only ever points at a tree the kernel verified (invariant 6).
7. **Adapters live in one crate**, `adapters`, with a module per implementation
   (`forge_local`, `forge_github`, `runtime_scripted`, `runtime_claude`). The two traits
   (`Forge`, `AgentRuntime`) are declared in `engine`. Four crates would add four
   manifests and hide nothing.

## Consequence

- Everything in M1 to M3 is testable without a container, a socket or a clock.
- `mandalia replay` is a loop over recorded commands.
- API reads are served from the in-memory `State`; the database is the durable copy and
  the source for history views (events, spend) that are not kept in memory.
- A second kernel process on the same data root must be refused (a lock on the database
  file), because the in-memory copy assumes one writer.
- Blocking calls to a forge happen on the outbox executor's thread, never under the
  engine mutex.
