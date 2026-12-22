# 0013 The AI program is a dependency that is installed

## Context

The Claude Code adapter needs the publisher's program in the step. Putting it into our images
or package needs the publisher's Commercial Terms from us. The owner was asked on 2026-12-21
whether it may ship in the package and said: "No, we can consider it a dependency to
install". So our images and package stay without it. A29 is untouched: it covers the kernel,
the interface, the built-in workflow and the step image, which are still never fetched.

## Decision

1. **A declared row.** The adapter's provider file names the program, one exact version and,
   per platform, the address, size and SHA-256, the terms link and the day the row was
   checked. One release names one version, so every installation of a release holds the same
   bytes (A27). A row without size and checksum cannot be installed, and a release refuses
   it. A person fills them in with `build/refresh.sh program`.
2. **One function fetches** (`adapters::program::install`, over `wire::Client::fetch_file`):
   only a declared row, only its address, no redirect, size-limited, hashed while written,
   then moved to `<data root>/programs/<name>/<version>/`, read and run only. A right copy
   is kept; a wrong one is replaced; other versions go once the new one is in.
3. **Agreement first.** The kernel refuses `InstallProgram` until the terms as linked were
   accepted. The answers file installs only with `accept_terms` on an account that needs it.
4. **An effect of the outbox**, run on a thread of its own because it takes minutes: progress
   in bytes, a 30 minute deadline, cancelled when the engine stops and started again from the
   beginning at the next start. A failure is kept as a sentence for the person.
5. **Checked again** before the first use of each day; a changed copy is removed.
6. **Only its runtime's steps** get the version's folder, read-only, at `/opt/program`.
7. `doctor` reports it, the install manifest lists what setup installed, uninstall removes
   it even when the instance's data is kept. A new pin is fetched at the next start when an
   older version is installed and the same terms were accepted in the kernel. The program
   never updates itself (`DISABLE_UPDATES=1`).

Without a connection, or without the program, everything else works and profiles stay on the
practice agent.

## Not confirmed

The real program was never downloaded or run. Whether the download host redirects (it would
be refused), and whether the program runs from a read-only folder, are open.
