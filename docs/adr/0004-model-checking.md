# 0004 Formal models are explicit-state models in Rust, checked exhaustively

## Context

`09-determinism.md` section 2.9 asks for small formal models of the attempt lifecycle,
the merge queue and the upgrade protocol, checked exhaustively at small bounds, in TLA+
or "a model checker native to Rust if a maintained one exists". TLA+ needs a Java
toolchain image; the build may download nothing outside the lock file and the pinned
toolchain image.

## Decision

Each model is a Rust module under `models/` (a test target of `testkit`): a state type,
a function that lists every successor of a state (every interleaving, loss, duplicate
and crash the table in section 2.9 names), and the properties as predicates. A
breadth-first explorer of about a hundred lines in `testkit` visits every reachable
state up to the bound, checks each safety property on every state and each "eventually"
property on every terminal state and every cycle-free path end, and prints the shortest
trace to a violation.

## Consequence

- The models run in `./check` with no extra tool, and their bounds are recorded in the
  build report.
- Liveness is checked only in the bounded form above (every maximal path ends in an
  accepted state), not as temporal logic under fairness.
- Each model names the code it models in a comment and the code names the model.
