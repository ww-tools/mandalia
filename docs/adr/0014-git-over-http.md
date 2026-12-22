# 0014 Git over HTTP for a worker of its own

Fills in spec 03-architecture.md section 6 ("Workspaces") and section 7.

## Context

Until now a worker of its own had to share the kernel's data volume: the saved code and the
workspaces were read and written as files. The spec has a worker on another computer clone
from the kernel over HTTP and push the request's branch after a successful step. Git's server
side (`git http-backend`) was written and tested, and had no address.

## Decision

1. **Three routes** on the workers' listener, under `/runner/v1/git/{project}.git`:
   `info/refs`, `git-upload-pack` and `git-receive-pack`. Only a registered worker may call.
   The built-in worker keeps using the folder directly.
2. **Who may do what is decided from the store, before anything of the request is read and
   again before git starts.** A worker reads a project's code only while it holds a live, not
   cancelled attempt in that project. It is not shown `refs/salvage` or `refs/candidates`. It
   writes only `refs/heads/t/<request>` of requests it holds such an attempt for. The commands
   at the start of a push are read by the kernel; a push naming anything else, a signed or
   shallow push, or one whose body is packed is refused without git running. Git is told the
   same names (`receive.hideRefs`), denies deletions and checks every object. `main` is never
   written over this road.
3. **The worker keeps a copy** of the main branch and of the branches of its requests in
   `repos/` of its own data folder, brought up to date before every step of a request. It
   sends the branch whenever it hands a branch over, which is what the built-in worker does in
   its folder. That includes a step that ended badly, so that both kinds of worker leave the
   same code behind.
4. **The worker's key** is given to git through the environment of that one run
   (`GIT_CONFIG_COUNT`, as an extra header for the kernel's address). It is in no argument,
   no address, no settings file and no message, and step containers are never given it (L9).
   Redirects are not followed.
5. **The merge candidate** is built by the worker in its copy and never sent: a candidate
   commit is dated by its parents, so the kernel builds the very same commit from main and
   the request's branch when it merges. A worker therefore needs no right to write anything
   but the request's branch. If the branch has moved meanwhile, the commit differs and the
   merge is refused and checked again.
6. **Caps.** Requests and answers are held in memory whole, so they are capped, not streamed:
   a push may send 64 MiB, a fetch may ask with 8 MiB (128 KiB when it is packed, because
   git unpacks it as it goes), an answer may be 256 MiB, one run of git may take 10 minutes,
   two requests of git are answered at a time, and 16 more may wait up to a minute (any
   further one is told the server is busy, so that git cannot take every thread the heartbeats
   need). An answer over the cap is refused (status 413), never cut short.

## What a person sees

When a project is too large for a worker of its own, the attempt's log says: "The project is
larger than a separate worker can fetch (the limit is 256 MB). Use the worker built into the
program for this project." A change too large to send says the same about 64 MB. The attempt
ends as a failure of the computer, not of the change: it is tried again, and after the usual
number of such failures the request is parked with a problem record.

## Limits

- A project whose history packs to more than 256 MiB can only be worked on by the built-in
  worker. Streaming, or fetching only part of the history, would lift this.
- The kernel's clean-up of workspaces and its salvage of unpushed commits reach the built-in
  worker's folder only. A worker of its own keeps its workspaces, and the commits an agent
  left outside the request's branch, in its own folder; nothing removes them yet.
- The workers' listener speaks plain HTTP. It is meant for one computer or a private network;
  a worker across an open network needs a tunnel.
- A request whose body is already read waits for its turn holding it: at most 16 of them.
  An answer is kept until the worker has taken it, after its turn has ended, so a worker that
  holds work and does not read could make the kernel keep many answers at once. Streaming the
  answers would end this.
- A push that is being taken in when the work ends is still applied. It can write only the
  branch of a request that worker held a moment before.
- When git's time limit ends a request, the helper git started for it is not ended by us; it
  ends when it next writes.
