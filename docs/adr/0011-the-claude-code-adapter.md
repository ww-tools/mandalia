# 0011 The Claude Code adapter

Milestone M6. Facts from the vendor's documentation, read 2026-12-21 (program 2.1.354). **Nothing
here was confirmed against a live run**: the adapter is tested against fixtures written by hand
from the documented shapes, and the live test is skipped unless it is handed a program and a key.

## Context

A step runs one headless program in a container that is its boundary (L8). The kernel's brief
is the whole instruction. The program has to say how it ended and what it cost.

## Decision

### Command line

`/opt/program/claude`, with standard input closed (nothing is attached to the container).

| Part | Reason |
|---|---|
| `-p "Read /in/brief.md and do what it says."` | Headless run; the brief is a file, so its length and text never reach the command line. |
| `--output-format stream-json --verbose` | One JSON value per line: the only form with usage, limits and errors as fields. |
| `--max-turns N` | The step's turn cap. |
| `--model <full id>` | The kernel chooses the model; no alias that moves. |
| `--max-budget-usd X` | The step's cost cap, only when the kernel gives one. The program's own estimate; it can overshoot by one answer. |
| `--permission-mode bypassPermissions` | The container is the boundary; a question nobody can answer would only stop the work. |
| `--permission-prompts none` | Nothing waits for an answer. |
| `--setting-sources user` | A project's settings, hooks and `CLAUDE.md` do not load: an unreviewed file must not start programs or add instructions. |
| `--strict-mcp-config` | No MCP server, since none is given. |
| `--no-session-persistence` | A step leaves no session behind. |

Never `--bare`: it ignores a subscription sign-in. `--effort` and `--json-schema` are not used;
`/out/result.json` stays the contract.

### Variables

| Variable | Reason |
|---|---|
| `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` | No update checks, telemetry, error reports or notes. |
| `DISABLE_TELEMETRY=1`, `DISABLE_ERROR_REPORTING=1`, `DISABLE_FEEDBACK_COMMAND=1`, `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY=1` | The same, named one by one. |
| `DISABLE_AUTOUPDATER=1`, `DISABLE_UPDATES=1` | A release names one version of the program; it never changes itself. |
| `CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL=1` | Not covered by the first switch. |
| `ENABLE_CLAUDEAI_MCP_SERVERS=false` | No connectors of the account. |
| `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1` | A step carries nothing to the next. |
| `CLAUDE_CODE_SUBPROCESS_ENV_SCRUB=1` | Programs the agent starts do not inherit the credential. |
| `CLAUDE_CONFIG_DIR=/tmp/claude-config` | Key accounts: an empty configuration folder of the step's own. |
| `ANTHROPIC_BASE_URL=https://api.anthropic.com`, `NODE_TLS_REJECT_UNAUTHORIZED=1`, and `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_CUSTOM_HEADERS`, `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CODE_USE_BEDROCK`, `_VERTEX`, `_FOUNDRY` empty | A project's own image may set them; with an open network that would send the key or the sign-in to a host nobody declared. |

`CLAUDE_CODE_RETRY_WATCHDOG` is never set: with it the program waits out a usage limit.

### What a launch needs

The launch names, and never holds: the key (`ANTHROPIC_API_KEY`) or the account's sign-in folder
(`CLAUDE_CONFIG_DIR`, writable because the program refreshes its sign-in there; it never gets the
key variable, which would win over the sign-in), the program folder at `/opt/program`, and the
hosts `api.anthropic.com` (and `platform.claude.com` for a sign-in). Until the worker can give
all of these, it refuses the step and says so.

### Reading the stream

Unknown types are ignored, broken lines counted, a line over 16 MiB dropped. An error or a
refused limit that a later answer of the model got past no longer counts. A result of subtype
`success` without `is_error` is finished, whatever happened on the way and whatever the exit code.
Otherwise, in order: a refused rate limit or `rate_limit` error is a usage limit;
`authentication_failed`, `oauth_org_not_allowed`, `account_on_hold`, `billing_error` reject the
credential; `error_max_turns` and `error_max_budget_usd` mean out of room (no result, not handed
back); `overloaded`, `server_error`, `model_not_found` and an `api_error` with no named error are an
infrastructure end; anything else, or no result
line, is a crash with the tokens seen so far and the cost marked as not known. Spend comes from
`modelUsage`, which includes the program's helpers. Files opened are `Read` calls under `/in`;
reads through a shell are not seen, so the figure is "at least".

A program the computer ended (its container stopped from outside, its relay lost, or its branch not
handed over) is sent with the same figures but as an infrastructure end: it is paid for once and
not counted against the request. A refused credential and a usage limit it had already said stay.

A command the agent runs could write to the program's own output and forge these lines. It can
misstate its own step's end and cost, and claim a usage limit, which holds the whole account;
the gates and the reviewer do not read them. So a cost over 10,000 dollars or below zero is
"not known", tokens are capped, and the kernel holds an account for at most 8 days on a claimed
reset time.

### Fuzzing

The reader has `fuzz_` property tests in `adapters` (any bytes, any cuts, odd values in known
fields) in place of a `fuzz/` folder.

## Signing in with the program itself

A sign-in account has a folder `logins/<account>/` below the data root, the program's own
`CLAUDE_CONFIG_DIR`. mandalia never opens, copies, hashes or backs up what is in it; database
backups hold records only. A copy could also make the sign-in invalid, so there are none per
attempt. Beside the folder is a note of when the sign-in was made and when it ends; the kernel
reads that note and keeps its own record of the sign-in in step with it, so `account sign-in`
works from the command line while the work engine runs.

- `account sign-in` runs `claude auth login` on a terminal in a container from the step image,
  with the program read-only and that one folder writable. The link is shown only when it is
  on one of the provider's declared hosts. The typed code goes to the program's input; nothing
  the program prints after it is kept, since a terminal repeats what is typed. One sign-in for
  each account at a time, ten minutes at most; the container is always removed, also one that
  a stopped work engine left, before the account's next use.
- The probe is `claude auth status --json`, then one run with `--max-turns 1` and no tools,
  which is what proves the sign-in works and gives a usage reading. A run that takes longer
  than one call of the engine goes on by itself; a later look takes its answer.
- A second sign-in that is cancelled or fails leaves the earlier one in place.
- In a step the folder is mounted writable, because the program refreshes its sign-in there.
  This departs from "read-only" (03 sections 6 and 12) for this one mode. What limits it: only
  that account's agent steps get it; before each use everything in the folder but
  `.credentials.json` and `.claude.json` is removed; hooks are off through a managed settings
  file mounted read-only; no MCP server is given. A step on such an account can read the
  sign-in, as a step on a key can read the key: the container is the boundary.
- Steps on one sign-in account run one at a time (the option's `parallel`, raised by
  `runtime_account.parallel`), until sharing between containers is confirmed live. A lock file
  keeps a sign-in or a probe from using a folder while a step has it; steps share it, as many
  as the scheduler lets run. A step stops waiting for it when it is stopped or out of time.
- Not limited: `.claude.json` is the program's own and is kept, though a step can write it,
  and the program may take settings from it. Whether it does is for the live run.
- The value is unknown to us, so it is taken out of a step's output by the token shapes the
  provider file declares.
- `ANTHROPIC_API_KEY` never reaches a step on a sign-in account: the variable is emptied.

The sign-in and test containers have no network of their own: the relay of ADR 0012 gives them the
provider's hosts and nothing else.

## A credential never leaves in a step's work

Redaction covers records, results and files, not commits. So before a workspace's commits go
anywhere (the hand-over, a salvage, or a later step going on from them) they are fetched into a
quarantine repository, and everything that is new in them is searched for the exact value of
every account's key: each new file content of each new commit, binary ones included, every file
name, and every commit message. The project's repository then takes them from that quarantine,
so what is taken is what was searched. Where something is found nothing is kept, the workspace
is removed, the attempt ends as a work failure whose finding names the place and the account and
never the value, and the person is told to replace the key. A declared output file needs no
search: redaction already takes the value out of it.

Known limits:

- Only the exact value is found. A key that is encoded (base64, hex), encrypted, split over two
  places or otherwise rewritten gets through.
- A value shorter than 8 bytes is not searched for.
- The value of a sign-in is not known. While an account has a sign-in on this computer, a word
  with the provider's token shape and at least 32 more characters is taken for one. A made-up
  token of that length in a project is taken too.
- A workspace of which git cannot read everything is moved aside on this computer as it is, and
  the next step starts from the project's branch.
- An account whose key cannot be looked up is not searched for. Where the settings themselves
  cannot be read, the engine takes and removes no work until they can.
- Commits left out of a salvage when a workspace is removed are dropped without a word to the
  person. A later step that finds such commits says so in its log.
- A command step that commits a key reports exit code 1 and the sentence in its log, with no
  finding.
- A file a step writes and does not commit stays in the workspace; it is searched only if it is
  committed.

## A live run still has to confirm

- Every flag is accepted together at the pinned version, and `--verbose` is needed.
- `--setting-sources user` keeps a project's `CLAUDE.md`, hooks and `.mcp.json` out.
- The key works with only `api.anthropic.com` reachable; a sign-in with the two hosts.
- The line sequence at a usage limit (status `rejected`, `error: rate_limit`,
  `api_error_status` 429) and at a refused credential; `resetsAt` in seconds; the spelling
  `rateLimitType`; `utilization` from 0 to 1.
- What an exhausted `overloaded` run ends with, and the exit codes.
- Assistant lines carry `message.id` and `message.usage`.
- The program runs as user 1000 on the step image with `HOME=/tmp`.
- `auth login` in a container prints its link and takes the pasted code on the terminal; a wrong
  code ends it with a failure.
- The field names of `auth status --json` (`loggedIn`, `authMethod`, `loginExpiresAt`) and the
  form of the end date.
- The two file names kept in the folder, and that `disableAllHooks` in the managed settings holds.
