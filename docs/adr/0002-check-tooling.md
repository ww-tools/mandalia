# 0002. Check tooling lives in the repository

## Context

The checks of spec 09 need structural rules, a dependency-direction test, an unused-dependency test, a licence test and a complexity budget. Off-the-shelf tools exist for each (ast-grep, cargo-deny, cargo-machete, cargo-nextest). The only requirements this repository places on a host are git and a container engine, the toolchain image is pinned by digest, and nothing may be downloaded outside the lock file.

## Decision

Structural rules, dependency direction, unused dependencies, licences, the name rules, the rule trace and the complexity budget are implemented in the in-repo `xtask` crate instead of ast-grep, cargo-deny and cargo-machete. Tests run with plain `cargo test` instead of nextest, for the same reason.

## Consequence

- Nothing is installed or downloaded beyond the lock file and the pinned image.
- Rules are text-level, not syntax-tree-level; each rule therefore carries two fixtures, one it must flag and one it must accept, so a rule that stops working fails the check.
- The advisory-database check (known vulnerabilities in locked dependencies) needs the network and is not done; it is listed under open gaps in PROGRESS.md.
  ADR 0006 replaces this consequence: the full check now runs `cargo audit` and `npm audit` (section 6).
- The xtask code is ours to maintain, and its own unit tests guard it.
