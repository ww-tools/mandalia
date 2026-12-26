-- True when a person set the ticket aside: only a person starts it again.
alter table tickets add column parked boolean not null default false;
-- How far this is from what was planned: 1 was noticed while building a planned ticket, 2 while building that one.
alter table tickets add column found_depth int not null default 0;
update tickets set found_depth = 1 where 'found-while-building' = any(labels);
create unique index one_sort_per_product on attempts (product_id) where state = 'running' and kind = 'sort';
