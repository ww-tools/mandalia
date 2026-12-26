create table products (
  id bigserial primary key,
  key text not null unique,
  slug text not null unique,
  name text not null,
  kind text not null default 'app',
  run_state text not null default 'new',
  idea text not null,
  internet boolean not null default false,
  publish_auto boolean not null default false,
  public_url text,
  main_commit text,
  released_commit text,
  folder_note text,
  crashes int not null default 0,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  removed_at timestamptz
);
create table plans (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  request text not null,
  state text not null,
  document jsonb,
  notes jsonb not null default '[]',
  problem text,
  created_at timestamptz not null default now(),
  approved_at timestamptz
);
create table interview_items (
  id bigserial primary key,
  plan_id bigint not null references plans on delete cascade,
  round int not null,
  position int not null,
  ask jsonb not null,
  answer text
);
create table screens (
  plan_id bigint not null references plans on delete cascade,
  id text not null,
  html text not null,
  primary key (plan_id, id)
);
create table milestones (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  name text not null,
  try_it text not null default '',
  position int not null default 0,
  starts_on date,
  due_on date,
  told_at timestamptz
);
create table components (id bigserial primary key, product_id bigint not null references products on delete cascade, name text not null, unique (product_id, name));
create table releases (id bigserial primary key, product_id bigint not null references products on delete cascade, name text not null, released_at timestamptz, unique (product_id, name));
create table tickets (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  number int not null,
  type text not null,
  title text not null,
  body text not null default '',
  status text not null,
  resume_status text,
  resolution text,
  priority text not null default 'medium',
  assignee text not null default 'claude',
  reporter text not null default 'person',
  estimate int,
  due_on date,
  component_id bigint references components on delete set null,
  milestone_id bigint references milestones on delete set null,
  release_id bigint references releases on delete set null,
  parent_id bigint references tickets on delete set null,
  rank double precision not null,
  labels text[] not null default '{}',
  criteria jsonb not null default '[]',
  plain_summary text,
  tried_since bigint not null default 0,
  start_rung int not null default 0,
  hold_until timestamptz,
  hold_reason text,
  branch_commit text,
  merged_commit text,
  reverts bigint references tickets,
  version int not null default 1,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now(),
  started_at timestamptz,
  closed_at timestamptz,
  search tsvector generated always as (to_tsvector('english', title || ' ' || body)) stored,
  unique (product_id, number)
);
create index on tickets (product_id, status, priority, rank);
create index on tickets using gin (search);
create table ticket_links (
  from_ticket bigint not null references tickets on delete cascade,
  to_ticket bigint not null references tickets on delete cascade,
  kind text not null,
  primary key (from_ticket, to_ticket, kind),
  check (from_ticket <> to_ticket)
);
create table comments (
  id bigserial primary key,
  ticket_id bigint not null references tickets on delete cascade,
  author text not null,
  body text not null,
  created_at timestamptz not null default now()
);
create table attachments (
  id bigserial primary key,
  ticket_id bigint not null references tickets on delete cascade,
  name text not null,
  media_type text not null,
  size bigint not null,
  hash text not null,
  created_at timestamptz not null default now()
);
create table attempts (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  plan_id bigint references plans on delete cascade,
  ticket_id bigint references tickets on delete cascade,
  kind text not null,
  state text not null default 'running',
  outcome text,
  model text,
  fresh boolean not null default false,
  returned boolean not null default false,
  detail text,
  fingerprint text,
  progress text,
  findings jsonb,
  input_commit text,
  output_commit text,
  started_at timestamptz not null default now(),
  last_progress_at timestamptz not null default now(),
  finished_at timestamptz,
  tokens_in bigint not null default 0,
  tokens_out bigint not null default 0,
  cost double precision
);
create index on attempts (state);
create index on attempts (ticket_id, id);
create unique index one_running_per_ticket on attempts (ticket_id) where state = 'running';
create unique index one_running_per_plan on attempts (plan_id) where state = 'running';
create table check_results (
  tree_hash text not null,
  config_hash text not null,
  passed boolean not null,
  detail text not null,
  at timestamptz not null default now(),
  primary key (tree_hash, config_hash)
);
create table questions (
  id bigserial primary key,
  product_id bigint references products on delete cascade,
  ticket_id bigint references tickets on delete cascade,
  kind text not null,
  ask jsonb not null,
  why text not null default '',
  default_at timestamptz,
  answer int,
  answered_at timestamptz,
  created_at timestamptz not null default now()
);
create unique index one_open_question_per_ticket on questions (ticket_id) where answered_at is null;
create table schedules (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  name text not null,
  cron text not null,
  timezone text not null default 'UTC',
  command text not null,
  enabled boolean not null default true,
  last_run_at timestamptz,
  last_ok boolean,
  last_output text,
  next_run_at timestamptz,
  unique (product_id, name)
);
create table usage_readings (
  name text primary key,
  used double precision not null,
  resets_at timestamptz,
  read_at timestamptz not null default now()
);
create table problems (
  fingerprint text primary key,
  message text not null,
  fix text not null default '',
  first_at timestamptz not null default now(),
  last_at timestamptz not null default now(),
  count int not null default 1,
  closed_at timestamptz
);
create table events (
  id bigserial primary key,
  product_id bigint,
  ticket_id bigint,
  kind text not null,
  actor text not null,
  payload jsonb not null default '{}',
  at timestamptz not null default now()
);
create index on events (ticket_id, id);
create index on events (product_id, id);
create table saved_views (id bigserial primary key, name text not null unique, query text not null);
create table automation_rules (id bigserial primary key, name text not null, rule jsonb not null, enabled boolean not null default true);
create table settings (key text primary key, value jsonb not null);
create table idempotency (key text primary key, response jsonb not null, status int not null, at timestamptz not null default now());
