# 0003 Workspaces are clones; the runner speaks the engine API; the kernel mounts volume sub-paths

## Context

`03-architecture.md` section 6 describes a workspace as a git worktree of the project's
bare repository, mounted into the step container. The kernel runs in a container with
the engine socket, and step containers are its siblings on the host's engine, so:

- a worktree's `.git` file points at the bare repository by absolute path, which does
  not exist inside the step container, and mounting the bare repository there would give
  the agent the project's main branch to rewrite (against L8 and L9);
- a sibling container cannot be given a path inside the kernel container, only a host
  path or a volume.

## Decision

1. A workspace is a **full local clone** of the project's bare repository at
   `work/<project>/<ticket>`, on branch `t/<ticket>`. After a step the runner fetches
   that branch from the workspace into the bare repository (and, for a remote forge,
   pushes it). The agent commits in its own clone and can reach nothing else.
2. The runner mounts the workspace, `/in`, `/out` and caches into the step container as
   **sub-paths of the data volume** (`volume-subpath`, engine 26 or newer; setup's
   minimum engine version is set accordingly). The data volume's name reaches the runner
   from the configuration setup wrote.
3. The runner talks to the engine over its socket with a small HTTP client of its own
   (create, start, wait, logs, kill, remove, list by label). No engine CLI is put in the
   kernel image.
4. The kernel container runs as root, because the engine socket requires it; step
   containers run as an unprivileged user, and the runner gives that user the workspace
   before the step starts.

## Consequence

- A clone costs disk per ticket; workspace garbage collection (R10) removes it after the
  grace period, after saving unpushed commits under `refs/salvage/`.
- Salvage is a fetch from the workspace into the bare repository, the same operation as
  the normal hand-over.
- A deployer who runs the kernel on a bind-mounted folder instead of a volume sets the
  host path in the configuration; the runner then mounts host sub-folders.
