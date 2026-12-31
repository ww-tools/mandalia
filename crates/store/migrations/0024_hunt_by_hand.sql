-- Hunts the person started run at any hour; one mandalia starts itself keeps to the work hours.
alter table hunts add column by_hand boolean not null default true;
