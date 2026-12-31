-- mandalia starts hunts itself in their work hours, unless the person took the product out.
alter table products add column hunts_itself boolean not null default true;
-- What ran of the product when a hunt ended: with nothing else running since, there is nothing new to hunt.
alter table hunts add column running text;
-- For hunts that ended before this was kept, where no change was finished since.
update hunts h set running = p.released_commit from products p where p.id = h.product_id and h.closed_at is not null
  and not exists (select 1 from tickets t where t.product_id = p.id and t.merged_commit is not null and t.closed_at > h.closed_at);
