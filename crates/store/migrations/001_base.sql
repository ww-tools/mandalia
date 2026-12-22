-- Version 1: every table the store starts with. A migration is never edited once released;
-- a change is a new numbered file.
--
-- One table per kind of stored row. `seq` keeps the order rows were first written (the kinds
-- the state keeps in order are loaded back in it), `id` names the row, `body` is the row as
-- JSON and `schema` is the version of that JSON. The columns after `body` are copies of
-- fields in the body, there only so that they can be searched and indexed.

CREATE TABLE schema_migrations (
  version INTEGER PRIMARY KEY,
  name TEXT NOT NULL
) STRICT;

CREATE TABLE meta (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL
) STRICT;

CREATE TABLE projects (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project_key TEXT
) STRICT;

CREATE TABLE tickets (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  state TEXT,
  kind TEXT,
  assignee TEXT,
  parent TEXT
) STRICT;
CREATE INDEX tickets_by_project_state ON tickets (project, state);
CREATE INDEX tickets_by_state ON tickets (state);

CREATE TABLE runs (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  state TEXT,
  ticket TEXT
) STRICT;
CREATE INDEX runs_by_project_state ON runs (project, state);
CREATE INDEX runs_by_ticket ON runs (ticket);

CREATE TABLE steps (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  run TEXT,
  state TEXT,
  name TEXT
) STRICT;
CREATE INDEX steps_by_run ON steps (run);

CREATE TABLE attempts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  run TEXT,
  step TEXT,
  ticket TEXT,
  runner TEXT,
  state TEXT
) STRICT;
CREATE INDEX attempts_by_step ON attempts (step);
CREATE INDEX attempts_by_run ON attempts (run);
CREATE INDEX attempts_by_state ON attempts (state);

CREATE TABLE runners (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  last_seen INTEGER
) STRICT;

CREATE TABLE accounts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL
) STRICT;

CREATE TABLE credentials (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  subject TEXT
) STRICT;

CREATE TABLE terms_accepted (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  option TEXT
) STRICT;

CREATE TABLE credential_checks (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  refused INTEGER
) STRICT;

CREATE TABLE waits (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  deadline INTEGER
) STRICT;
CREATE INDEX waits_by_deadline ON waits (deadline);

CREATE TABLE incidents (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  kind TEXT,
  state TEXT,
  fingerprint TEXT,
  last INTEGER
) STRICT;
CREATE INDEX incidents_by_state ON incidents (state);

-- The outbox: the effects the kernel asked the world for. `claimed` is not part of the
-- body: it says an executor has taken the row in this run of the program.
CREATE TABLE outbox (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  state TEXT,
  kind TEXT,
  next_try INTEGER,
  created INTEGER,
  tries INTEGER,
  claimed INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX outbox_by_state_next_try ON outbox (state, next_try);

CREATE TABLE services (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  enabled INTEGER
) STRICT;

CREATE TABLE schedules (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  enabled INTEGER,
  next_due INTEGER
) STRICT;

CREATE TABLE artifacts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  ticket TEXT,
  run TEXT,
  name TEXT
) STRICT;
CREATE INDEX artifacts_by_ticket ON artifacts (ticket);

CREATE TABLE gate_results (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  tree TEXT,
  gate TEXT,
  at INTEGER
) STRICT;
CREATE INDEX gate_results_by_tree ON gate_results (tree);

CREATE TABLE verdicts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  tree TEXT,
  patch_id TEXT,
  at INTEGER
) STRICT;
CREATE INDEX verdicts_by_tree ON verdicts (tree);

CREATE TABLE flakes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  test TEXT,
  quarantined INTEGER
) STRICT;

CREATE TABLE finding_classes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  class TEXT
) STRICT;

CREATE TABLE eval_cases (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  ticket TEXT,
  project TEXT,
  at INTEGER
) STRICT;
CREATE INDEX eval_cases_by_ticket ON eval_cases (ticket);

CREATE TABLE spend (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  ticket TEXT,
  at INTEGER
) STRICT;
CREATE INDEX spend_by_time ON spend (at);

CREATE TABLE changes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  verified INTEGER
) STRICT;

CREATE TABLE drafts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT
) STRICT;

CREATE TABLE onboardings (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT
) STRICT;

-- What was spent, kept for good: the `spend` table above loses rows when the state prunes
-- them, this one does not, so that totals over a long time stay true.
CREATE TABLE spend_log (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL,
  project TEXT,
  ticket TEXT,
  account TEXT,
  profile TEXT,
  brief TEXT,
  step_kind TEXT,
  outcome TEXT,
  cost INTEGER NOT NULL,
  tokens_in INTEGER NOT NULL,
  tokens_out INTEGER NOT NULL,
  cost_known INTEGER NOT NULL
) STRICT;
CREATE INDEX spend_log_by_time ON spend_log (at);

-- The audit log. Appended to, never changed; the state is not rebuilt from it.
CREATE TABLE events (
  seq INTEGER PRIMARY KEY,
  stream TEXT NOT NULL,
  kind TEXT NOT NULL,
  schema INTEGER NOT NULL,
  actor TEXT NOT NULL,
  at INTEGER NOT NULL,
  payload TEXT NOT NULL
) STRICT;
CREATE INDEX events_by_stream ON events (stream, seq);
CREATE INDEX events_by_time ON events (at, seq);
CREATE INDEX events_by_kind ON events (kind, seq);

-- The recorded inputs of the last ticks, a ring the engine trims to a count of ticks.
CREATE TABLE replay (
  seq INTEGER PRIMARY KEY,
  tick INTEGER NOT NULL,
  at INTEGER NOT NULL,
  input TEXT NOT NULL
) STRICT;
CREATE INDEX replay_by_tick ON replay (tick);

-- A request key seen before, a fingerprint of the request it came with, and the answer given
-- the first time.
CREATE TABLE idempotency (
  id TEXT PRIMARY KEY,
  request TEXT NOT NULL,
  at INTEGER NOT NULL,
  response TEXT NOT NULL
) STRICT;
CREATE INDEX idempotency_by_time ON idempotency (at);

-- Whole numbers the store counts for itself, outside the state. `backup` is the number of the
-- last backup made: backups are ordered by it, never by the clock of whoever asked.
CREATE TABLE counters (
  name TEXT PRIMARY KEY,
  value INTEGER NOT NULL
) STRICT;
INSERT INTO counters (name, value) VALUES ('backup', 0);
