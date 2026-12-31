-- What the builder of a hunt's ticket measured, before and after.
alter table hunt_findings add column measured jsonb;
