-- When the person said they tried what a milestone brings. Home asks while this is before
-- `finished_at`, so one finished again is asked about again. What was finished before is not.
alter table milestones add column tried_at timestamptz;
update milestones set tried_at = now() where finished_at is not null;
