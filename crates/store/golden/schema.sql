user_version = 1

-- table accounts
CREATE TABLE accounts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL
) STRICT;

-- table artifacts
CREATE TABLE artifacts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  ticket TEXT,
  run TEXT,
  name TEXT
) STRICT;

-- table attempts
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

-- table changes
CREATE TABLE changes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  verified INTEGER
) STRICT;

-- table counters
CREATE TABLE counters (
  name TEXT PRIMARY KEY,
  value INTEGER NOT NULL
) STRICT;

-- table credential_checks
CREATE TABLE credential_checks (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  refused INTEGER
) STRICT;

-- table credentials
CREATE TABLE credentials (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  subject TEXT
) STRICT;

-- table drafts
CREATE TABLE drafts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT
) STRICT;

-- table eval_cases
CREATE TABLE eval_cases (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  ticket TEXT,
  project TEXT,
  at INTEGER
) STRICT;

-- table events
CREATE TABLE events (
  seq INTEGER PRIMARY KEY,
  stream TEXT NOT NULL,
  kind TEXT NOT NULL,
  schema INTEGER NOT NULL,
  actor TEXT NOT NULL,
  at INTEGER NOT NULL,
  payload TEXT NOT NULL
) STRICT;

-- table finding_classes
CREATE TABLE finding_classes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  class TEXT
) STRICT;

-- table flakes
CREATE TABLE flakes (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  test TEXT,
  quarantined INTEGER
) STRICT;

-- table gate_results
CREATE TABLE gate_results (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  tree TEXT,
  gate TEXT,
  at INTEGER
) STRICT;

-- table idempotency
CREATE TABLE idempotency (
  id TEXT PRIMARY KEY,
  request TEXT NOT NULL,
  at INTEGER NOT NULL,
  response TEXT NOT NULL
) STRICT;

-- table incidents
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

-- table meta
CREATE TABLE meta (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL
) STRICT;

-- table onboardings
CREATE TABLE onboardings (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT
) STRICT;

-- table outbox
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

-- table projects
CREATE TABLE projects (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project_key TEXT
) STRICT;

-- table replay
CREATE TABLE replay (
  seq INTEGER PRIMARY KEY,
  tick INTEGER NOT NULL,
  at INTEGER NOT NULL,
  input TEXT NOT NULL
) STRICT;

-- table runners
CREATE TABLE runners (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  last_seen INTEGER
) STRICT;

-- table runs
CREATE TABLE runs (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  state TEXT,
  ticket TEXT
) STRICT;

-- table schedules
CREATE TABLE schedules (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  enabled INTEGER,
  next_due INTEGER
) STRICT;

-- table schema_migrations
CREATE TABLE schema_migrations (
  version INTEGER PRIMARY KEY,
  name TEXT NOT NULL
) STRICT;

-- table services
CREATE TABLE services (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  enabled INTEGER
) STRICT;

-- table spend
CREATE TABLE spend (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  project TEXT,
  ticket TEXT,
  at INTEGER
) STRICT;

-- table spend_log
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

-- table steps
CREATE TABLE steps (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  run TEXT,
  state TEXT,
  name TEXT
) STRICT;

-- table terms_accepted
CREATE TABLE terms_accepted (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  option TEXT
) STRICT;

-- table tickets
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

-- table verdicts
CREATE TABLE verdicts (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  tree TEXT,
  patch_id TEXT,
  at INTEGER
) STRICT;

-- table waits
CREATE TABLE waits (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  schema INTEGER NOT NULL,
  body TEXT NOT NULL,
  deadline INTEGER
) STRICT;

-- index artifacts_by_ticket
CREATE INDEX artifacts_by_ticket ON artifacts (ticket);

-- index attempts_by_run
CREATE INDEX attempts_by_run ON attempts (run);

-- index attempts_by_state
CREATE INDEX attempts_by_state ON attempts (state);

-- index attempts_by_step
CREATE INDEX attempts_by_step ON attempts (step);

-- index eval_cases_by_ticket
CREATE INDEX eval_cases_by_ticket ON eval_cases (ticket);

-- index events_by_kind
CREATE INDEX events_by_kind ON events (kind, seq);

-- index events_by_stream
CREATE INDEX events_by_stream ON events (stream, seq);

-- index events_by_time
CREATE INDEX events_by_time ON events (at, seq);

-- index gate_results_by_tree
CREATE INDEX gate_results_by_tree ON gate_results (tree);

-- index idempotency_by_time
CREATE INDEX idempotency_by_time ON idempotency (at);

-- index incidents_by_state
CREATE INDEX incidents_by_state ON incidents (state);

-- index outbox_by_state_next_try
CREATE INDEX outbox_by_state_next_try ON outbox (state, next_try);

-- index replay_by_tick
CREATE INDEX replay_by_tick ON replay (tick);

-- index runs_by_project_state
CREATE INDEX runs_by_project_state ON runs (project, state);

-- index runs_by_ticket
CREATE INDEX runs_by_ticket ON runs (ticket);

-- index spend_by_time
CREATE INDEX spend_by_time ON spend (at);

-- index spend_log_by_time
CREATE INDEX spend_log_by_time ON spend_log (at);

-- index steps_by_run
CREATE INDEX steps_by_run ON steps (run);

-- index tickets_by_project_state
CREATE INDEX tickets_by_project_state ON tickets (project, state);

-- index tickets_by_state
CREATE INDEX tickets_by_state ON tickets (state);

-- index verdicts_by_tree
CREATE INDEX verdicts_by_tree ON verdicts (tree);

-- index waits_by_deadline
CREATE INDEX waits_by_deadline ON waits (deadline);
