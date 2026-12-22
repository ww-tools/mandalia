# 0010 The kernel image and the step image, and how they are run

Fills in ADR 0003 and the release design for the second half of M5.

## Context

A release carries two images and nothing may be fetched or built on the person's computer.
The kernel needs `git`; a step needs a shell, `git` and the program that plays the practice
agent. Building the images must not install anything from a package index, so that what is
built tonight can be built again.

## Decision

1. **One base**, pinned by digest and listed in `stack.toml`: `buildpack-deps:trixie-scm`,
   the official image of Debian 13 that already holds `git` and a shell.
2. **The kernel image** is the base, the program (built for
   `x86_64-unknown-linux-musl` with `--locked --offline`, so it needs no library of the
   base) and the interface folder when `web/dist` exists.
3. **The step image** is the base and the same program. It has no entry point: the worker
   gives each step its command. The practice agent runs as `mandalia step play FILE`.
4. `build/images.sh` builds both and writes their ids; the release script will call it.
   The id is the one the engine knows the image by (with the containerd image store that
   is the manifest's digest, not the settings' digest that `--iidfile` writes).
5. **The kernel container** is run from the image id with an init process, one volume on
   `/data`, the engine socket, and `serve --listen-all`: a published port and another
   container cannot reach a listener on the container's own loopback. Whoever starts the
   container publishes the port to the computer's loopback only. `data/kernel.address`
   still says `127.0.0.1`, which is what a command inside the container uses.
6. **The settings** name the step image (`runner.builtin.step_image`) and the volume
   (`runner.builtin.data_volume`), from which each step gets only the sub-paths it needs
   (ADR 0003). Both are place keys; the program that creates the kernel container sets
   them.
7. **A step's network** is what both the role allows and the agent program needs. The
   practice agent calls nobody, so its step has no network although the role of a builder
   allows one.
8. **A worker that starts** first removes every container that carries its own name: it
   holds no step yet, and a container left by its earlier run would go on writing to a
   workspace that is about to be handed out again.
9. **One worker for each data folder.** Whichever worker works on a folder, the built-in one
   or one of its own, holds the lock of `worker.lock` in it; a second one is refused. The
   system lets go of the lock when the process ends, however it ends.
10. **The end-to-end tests run on an internal network**, so nothing they show can have been
    fetched while they ran. The one thing building the images may download is the base, on an
    engine that does not have it yet.

## Consequence

- **A worker on its own** (`mandalia runner`) shares the data volume with the kernel in
  this version, because workspaces and the saved code are read and written as files and
  there is no `git` over HTTP between them yet. It therefore works on the same computer,
  and it is refused while the built-in worker is on: the two would tidy away each other's
  files. A worker on another computer needs that transport first.
- The images are large (the base is about half a gigabyte unpacked), mostly `git` and its
  surroundings.
- Without `web/dist` the kernel image holds an empty interface folder and serves no pages.
- A new digest of the base is an edit to the two Dockerfiles and `stack.toml`.
