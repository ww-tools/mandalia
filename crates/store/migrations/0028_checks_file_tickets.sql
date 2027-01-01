-- A timed job may file a ticket for what it finds. `found` and `dropped` are what it read at its
-- last look, `ticket_id` what it filed, `filed_items` and `section` what that ticket lists.
-- `repeats` counts finished tickets in a row that left their items on the list, `judged` says
-- the last one was counted, `stopped` why no more are filed.
alter table schedules
  add column files_ticket jsonb,
  add column found int,
  add column dropped int not null default 0,
  add column note text,
  add column ticket_id bigint references tickets on delete set null,
  add column filed_at timestamptz,
  add column filed_items text[] not null default '{}',
  add column section text,
  add column repeats int not null default 0,
  add column judged boolean not null default true,
  add column stopped text;
alter table tickets add column schedule_id bigint references schedules on delete set null;
-- However a check's ticket is dropped, the check stops.
create function check_ticket_dropped() returns trigger language plpgsql as $$
begin
  update schedules set stopped = 'dropped', judged = true where id = new.schedule_id;
  return null;
end $$;
create trigger check_ticket_dropped after update on tickets for each row
  when (new.schedule_id is not null and new.resolution in ('dropped', 'duplicate') and old.resolution is distinct from new.resolution)
  execute function check_ticket_dropped();
