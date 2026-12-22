# 0006 The supported stack, from database to interface

Supersedes point 4 of ADR 0001 (the HTTP crates) and the last-but-one consequence of
ADR 0002 (no advisory check). Researched from primary sources on 2026-12-21; every date
below was read on the publisher's own page and re-checked by a second reader, unless it
is marked "inferred".

## Context

The owner wants every layer on a line that is supported for a long time, robust,
well-tested, easy to maintain and resilient. Three facts shape what that can mean here:

- Some layers publish real long-term-support lines with end dates: Debian, Node.js,
  tokio, SQLite (a pledge, not a branch).
- Most of the Rust and web ecosystems publish none. Rust itself supports only the newest
  stable release (six weeks). For these the support comes from our own pin and a dated
  review, not from the publisher.
- Three things in the tree before this decision were on dead or ending lines: the build
  image was Debian 12 (regular security support ended 2026-07-11), the planned HTTP
  server `tiny_http` has had no release since 2022-10-06, and `rusqlite 0.32` resolves
  to a SQLite binding inside the range of RUSTSEC-2026-0459.

## Decision

### 1. Three support classes, and every dependency is in exactly one

| Class | Meaning | What we owe it |
|---|---|---|
| `lts` | The publisher names a long-term line and an end date | Stay on the line; move to the next line before the end date |
| `stable` | A 1.x-or-later major with years of record, no published end | Stay on the major; refresh the lock monthly |
| `pinned` | A 0.x or rolling line | Exact line, **confined to the crates named for it**, reviewed on a date |

Confinement is what makes a `pinned` dependency cheap to replace: it is reachable from
one crate (or the few listed), behind that crate's own types.

### 2. The lines

Runtime, shipped to the person:

| Layer | Choice | Class | Supported until | Confined to |
|---|---|---|---|---|
| Database | SQLite 3.55.x, bundled | `lts` | 2050 (publisher's pledge for format and API) | |
| Database binding | `rusqlite 0.44` (`bundled`, `backup`) | `pinned` | none published | `store` |
| Async runtime | `tokio ~1.53` | `lts` | 2027-09 | `wire` |
| HTTP, both directions | `hyper 1` | `stable` | none published | `wire` |
| HTTP glue | `hyper-util 0.1`, `http-body-util 0.1` | `pinned` | none published | `wire` |
| TLS | `rustls 0.23` with `ring`, `hyper-rustls 0.27`, `webpki-roots` | `pinned` | none published | `wire` |
| Serialisation | `serde 1`, `serde_json 1` | `stable` | none published | |
| Settings files and project manifests | `toml 1` | `stable` | none published | `config`, `agents`, `setup`, `xtask`, `domain` (the project manifest) |
| Settings edits that keep comments | `toml_edit 0.25` | `pinned` | none published | `config` |
| Digests | `sha2 0.11` | `pinned` | none published | `config`, `setup`, `store`, `engine`, `domain` (ticket fingerprints, gate hashes) |
| Random bytes for tokens | `getrandom 0.4` | `pinned` | none published | `api`, `setup` |
| Reading an HTTP date (setup's clock check) | `httpdate 1` | `stable` | none published | `setup` |
| Kernel and step image base | Debian 13 "trixie", by digest | `lts` | 2028-08-09 security team, 2030-06-30 LTS | |
| Interface | React 19, React DOM 19 | `stable` | none published | |
| Interface theme files | `smol-toml 1` | `stable` | none published | |
| Typefaces | `@fontsource/*` 5, bundled at build | `stable` | none published | |
| Window (Windows) | WebView2 Evergreen runtime | rolling, updated by Windows | none published | |
| Window (Linux) | WebKitGTK 4.1 from Debian 13 | `lts` | with Debian 13 | |
| Window crates | `tao 0.38`, `wry 0.58` | `pinned` | none published | `shell` |
| Container engine | Engine API 1.45 or newer, read from `GET /version`; tested on 29.x; a warning below 29 | rolling | none published | |

Build and test only:

| Layer | Choice | Class | Supported until |
|---|---|---|---|
| Rust toolchain | exact `1.100.1`, edition 2024 | `pinned` | the next stable release (about 2026-12-24, inferred) |
| Build image | `rust:1.100.1-trixie`, by digest | `lts` base | with Debian 13 |
| Node.js | 26.x, by image digest | `lts` | 2029-04-30 |
| TypeScript | 6.0.x | `stable` | none published; 7.x waits for the lint stack to accept it |
| Vite 8, Vitest 5, Playwright 1 | exact versions | `stable` | none published |
| ESLint 10 | exact version | `lts` (published phases) | none set yet |
| `typescript-eslint 8` | exact version | `pinned` | newest only |
| Property tests | `proptest 1` | `stable` | none published |
| Advisory check | `cargo-audit`, exact version, built from source in the build image | `pinned` | none published |
| Test certificates for `wire`'s TLS tests | `rcgen`, a dev-dependency of `wire` only | `pinned` | none published |

Licences: every dependency carries one from the permissive list in `rules/licences.toml`.
`webpki-roots` is data under CDLA-Permissive-2.0; the owner accepted that licence on
2026-12-21.

Rejected: `tiny_http` (dormant); `ureq` (a second HTTP implementation, and its unix-socket
path needs its semver-exempt API); `axum` (a 0.x framework over the hyper we already
need, for a route table we keep ourselves); Tauri (no window we need that `tao` and `wry`
do not give); Alpine and Debian 12 bases; Node 24 (ends a year sooner); the paid
Ferrocene toolchain.

### 3. One crate owns the network: `wire`

`wire` is the only crate that depends on tokio, hyper, hyper-util, rustls. It offers
plain blocking functions and types of its own:

- **serve**: bind a loopback TCP port or a unix socket and call a handler
  `Fn(Request) -> Response` on a bounded worker pool; a response body may be bytes or a
  stream fed from a channel (server-sent events); limits on header size, body size,
  connections and time are set in one place and tested.
- **send**: a blocking client over TCP, TLS, a unix socket (the container engine, the
  runner to the kernel) and, on Windows, a named pipe; one timeout policy; response body
  as bytes or as a line stream.
- **forward**: relay a request to an upstream, including a protocol upgrade (the gateway).

Everything else in the kernel stays synchronous, as ADR 0001 decided: `domain` pure,
`store` and `engine` on threads, the engine behind one writer. Async code does not leave
`wire`. A structural rule enforces it.

### 4. How the database is run

SQLite is opened by `store` only, with write-ahead logging, `synchronous=FULL`, foreign
keys on, a busy timeout, and `STRICT` tables. The schema version lives in `user_version`;
migrations only go forward, each tested from every earlier version; an online backup is
taken before a migration (the `backup` feature) and `quick_check` runs at every start.
The kernel refuses a database written by a newer schema instead of guessing.

### 5. One table, checked

`stack.toml` at the repository root lists every direct dependency, image and tool with:
name, layer, kind, line, class, `until`, `review_by`, `only_in`, why, source. `xtask
stack` (part of `./check --fast`, offline) fails when:

- a direct dependency of any crate, or of `web/package.json`, is missing from the table;
- a manifest asks for a different line than the table, or the lock file holds a version
  outside it;
- a `pinned` dependency is used outside its `only_in` crates;
- a `FROM` line names an image without a digest, or a digest the table does not list;
- `rust-toolchain.toml`, the build image and `rustc --version` disagree;
- an entry has no class, no source or no `review_by`.

It prints a warning 60 days before any `until` or `review_by` date. The release build
(`build/build.sh` today and `MANDALIA_RELEASE=1 ./check`; `build/release.sh` once M10 adds it)
refuses to cut a release once one has passed. Dates gate a release;
they never change what a release contains.

`docs/stack.md` is generated from the table, in plain words, for the owner.

### 6. Known vulnerabilities

The full check runs `cargo audit` against a copy of the RustSec database fetched in the
networked fetch stage, and `npm audit` in the interface's fetch stage. A finding fails
the check unless it is listed in `stack.toml` with a reason and a `review_by` date.

### 7. Refresh

- **Monthly, and on any advisory:** `build/refresh.sh` updates the Rust lock file inside
  the lines of the table, reports newer versions inside each exact npm pin and a newer
  digest for each pinned image tag, keeps the old lock file beside the new one, and tells
  the person to run the full check. It changes no line and no digest by itself: a moved
  digest or pin is an edit to `stack.toml` that a person makes and the check then holds.
- **Rust toolchain:** move the pin within two weeks of each stable release, never more
  than one release behind. This is the only support a Rust toolchain has.
- **A line change** (next tokio LTS, next Debian, next Node LTS, a new 0.x) is a change to
  `stack.toml` with its own review, made before the `until` date.

## Consequence

- The kernel gains tokio and hyper, a larger tree than `tiny_http`. In exchange the
  HTTP parser is the most used and most tested one in Rust, and one crate absorbs every
  future change to it.
- No layer is unsupported today, and each one has a date on which someone must look again.
- The honest limit: outside Debian, Node, tokio and SQLite nobody promises long-term
  support. For those layers "LTS" here means our pin, our confinement rule and our dated
  review. The table says which is which.
- `x86_64-pc-windows-gnu` is a Tier 1 target whose own page says it has no maintainers.
  It stays, because the build must run in a Linux container; it is a watched risk.
- Debian 13's webview package can lag upstream WebKitGTK by a patch release or two; the
  monthly refresh picks up the security archive.
