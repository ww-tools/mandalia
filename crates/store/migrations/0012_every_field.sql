-- Every ticket gets every field. `set_by_person` names those the person set, which mandalia never
-- changes. `due_worked_at` is when mandalia last worked out the date. `found_from` is the ticket
-- that was being built when this one was noticed.
alter table tickets
  add column set_by_person text[] not null default '{}',
  add column due_worked_at timestamptz,
  add column found_from bigint references tickets on delete set null;
-- An empty field is nobody's, however it became empty. What mandalia then fills in is its own.
create function empty_is_nobodys() returns trigger language plpgsql as $$
begin
  new.set_by_person := array(select distinct f from unnest(new.set_by_person) f where to_jsonb(new)->>f is not null);
  return new;
end $$;
create trigger empty_is_nobodys before insert or update on tickets
  for each row when (new.set_by_person <> '{}') execute function empty_is_nobodys();
-- What was there before this time was filled in for the person, though the history names them.
-- The last change of a field decides: one the person emptied is not theirs.
update tickets t set set_by_person = coalesce((
  select array_agg(l.field) from (
    select distinct on (c->>'field') c->>'field' as field, c->>'to' as value
    from events e cross join lateral jsonb_array_elements(e.payload->'changes') c
    where e.ticket_id = t.id and e.kind = 'ticket.edited' and e.actor = 'person' and e.at >= '2026-12-28T06:00:00Z'
      and c->>'field' in ('estimate','milestone_id','release_id','component_id','due_on')
    order by c->>'field', e.id desc) l
  where l.value is not null), '{}');
