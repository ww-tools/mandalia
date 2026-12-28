-- How many helpers a step started.
alter table attempts add column helpers integer not null default 0;
