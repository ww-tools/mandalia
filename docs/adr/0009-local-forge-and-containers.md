# 0009 The local forge, the workspaces and the engine client

Fills in ADR 0001 points 6 and 7 and ADR 0003 for the crate `adapters` (first half of M5).

## Context

The agent writes everything in its workspace, `.git` included, and its output folder. The
kernel later reads both as root. The engine, the git program and the files they answer with
are outside input.

## Decision

### Git

1. The `git` program is run with an empty environment apart from the search path, no system
   or user settings, settings given on the command line (no hooks, no file watcher, no
   credential helper, only `file` and `https` transports), `--git-dir` always named, and a
   time limit. `safe.directory` is repeated in `--upload-pack`, because git drops
   command-line settings for the half that reads another repository.
2. Clones are made with `--no-hardlinks`. A hard link would share the project's own object
   files with the workspace, and giving the workspace to the step user would give those
   away too.
3. Before git runs on a workspace again, links, pipes, sockets and lock files are removed
   from `.git`, so are `commondir`, `alternates`, grafts and `shallow`, and the settings file
   is written anew. Ref names chosen by the agent are never passed back to git.
4. Preparing a step drops changes that were never committed. Commits stay. A step that only
   reads, or that looks at one commit (checks, review, the merge candidate), gets a new
   clone, after the old one's unpushed commits are salvaged. Cleaning the old one is not
   enough: ignored files, `info/exclude`, marks in the index and hand-written objects would
   let the checks run on something other than the tree their result is kept under. The price
   is one clone for each checkout, and `setup` fetches again unless the project has caches.
   The change's tests are put on the base with `git checkout`, so their mode is kept.
5. A workspace that cannot be salvaged (damaged, or `.git` moved away) is moved whole to
   `salvage-folders/` instead of deleted, so removal always ends and loses nothing. A step
   that git cannot prepare in an existing workspace does the same and starts a new one.
   Salvage takes what any ref of the workspace points at, and every stash.
6. The grace period before removal is the domain's; the adapter removes when asked.
7. The merge candidate is a merge commit made with `merge-tree` and `commit-tree` in the
   bare repository, kept under `refs/candidates/<ticket>`.

### Local forge

8. A merge is `git update-ref <main> <candidate> <expected>`. A candidate that `main`
   already holds answers "merged", so a repeated effect is harmless. A candidate not built
   on the expected commit is refused, so `main` never goes back. `main` is the branch the
   bare repository's `HEAD` names.
9. Change requests and statuses are JSON files under `repos/<project>.git/<product>/`.
10. Smart HTTP hands one request to `git http-backend`. A push can write `refs/heads/t/*`
    only. Request and answer are held in memory.

### Containers

11. The client refuses an engine whose newest interface is older than 1.45, or which no
    longer accepts 1.45. An image is named by id only; there is no pull, build or load call.
12. Every step container: user 1000:1000, all capabilities dropped, no new privileges,
    4096 processes, memory limit without extra swap, processor limit, network `none` unless
    the step is `open` (then `bridge`), log files capped at twice 50 MB.

### The runtime seam

13. A runtime says what to run in the container (`launch`) and reads what the ended
    container left (`read`). There is **no trait yet**: the scripted runtime needs no
    container to be played, so the runner's tests use it directly as their fake. The Claude
    Code runtime (M6) is the second implementation and brings the trait.

## Consequence

- The kernel image needs `git` with its `http-backend` and `remote-https` helpers.
- Nothing copies a merged change back into the folder a project was added from.
- A runner that may push can push to any ticket branch of the project, not only its own.
- A git that runs out of time is killed; a helper it started may run on until it finishes.
- The engine's request and answer shapes rest on the published 1.45 description
  (`crates/adapters/fixtures/engine`), not yet on a real engine.
