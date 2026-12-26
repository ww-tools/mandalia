-- True once mandalia made the ticket simpler by itself. Only a person moving it to To do clears it.
alter table tickets add column simplified boolean not null default false;
-- Those the person already had made simpler, in the words older versions added to them.
update tickets set simplified = true where status <> 'done' and body like '%The person chose a simpler version: several full tries failed.%';
