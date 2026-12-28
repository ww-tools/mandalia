-- The day the person expects a version to come out. The day it did is `released_at`.
alter table releases add column due_on date;
