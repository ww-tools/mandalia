-- A milestone says what it brings and is finished on a day. `no_milestone` marks a ticket the
-- person took out, so that mandalia does not put it back.
alter table milestones
  add column description text not null default '',
  add column finished_at timestamptz;
alter table tickets add column no_milestone boolean not null default false;
update milestones m set finished_at = coalesce((select max(closed_at) from tickets t where t.milestone_id = m.id and t.type <> 'epic'), now())
  where exists (select 1 from tickets t where t.milestone_id = m.id and t.type <> 'epic' and t.resolution = 'done')
    and not exists (select 1 from tickets t where t.milestone_id = m.id and t.type <> 'epic' and t.status <> 'done');
create function back_in_a_milestone() returns trigger language plpgsql as $$
begin
  new.no_milestone := false;
  return new;
end $$;
create trigger back_in_a_milestone before insert or update on tickets
  for each row when (new.milestone_id is not null and new.no_milestone) execute function back_in_a_milestone();
-- Here and not in the store, so that every way of writing a ticket counts. Only a change acts: a
-- milestone the person opened again stays open until another of its tickets is closed.
create function milestone_follows_tickets() returns trigger language plpgsql as $$
begin
  if new.status <> 'done' then
    if tg_op = 'INSERT' or old.status = 'done' or old.milestone_id is distinct from new.milestone_id then
      update milestones set finished_at = null where id = new.milestone_id;
    end if;
  elsif tg_op = 'UPDATE' and old.status <> 'done' then
    update milestones m set finished_at = now() where m.id = new.milestone_id and m.finished_at is null
      and not exists (select 1 from tickets t where t.milestone_id = m.id and t.type <> 'epic' and t.status <> 'done')
      and exists (select 1 from tickets t where t.milestone_id = m.id and t.type <> 'epic' and t.resolution = 'done');
  end if;
  return null;
end $$;
create trigger milestone_follows_tickets after insert or update of status, milestone_id on tickets
  for each row when (new.milestone_id is not null and new.type <> 'epic') execute function milestone_follows_tickets();
