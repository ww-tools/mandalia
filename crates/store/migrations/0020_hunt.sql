-- A performance hunt is started by the person and goes on until one of its steps gave an answer, or
-- it could not. What it found is kept, so that later rounds can be compared with it and shown.
create table hunts (
  id bigserial primary key,
  product_id bigint not null references products on delete cascade,
  started_at timestamptz not null default now(),
  finished_at timestamptz,
  -- The version of main that was measured, and what did not become a ticket and why.
  commit_hash text,
  note text
);
create unique index one_hunt_per_product on hunts (product_id) where finished_at is null;
create table hunt_findings (
  id bigserial primary key,
  hunt_id bigint not null references hunts on delete cascade,
  finding jsonb not null,
  -- The ticket filed for it, or the one that covered it already.
  ticket_id bigint references tickets on delete set null,
  filed boolean not null
);
create unique index one_hunt_step_per_product on attempts (product_id) where state = 'running' and kind = 'hunt';
