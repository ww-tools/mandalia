-- Keys a product had before, kept for good: they lead to it still and are never given to another.
-- No reference to products, and nothing fails when it is there already, so that an older backup
-- can be put back over this database and be brought up to date again.
create table if not exists old_keys (
  key text primary key,
  product_id bigint not null
);
-- The product a key leads to, the one it has now before one it had.
create or replace function product_of(wanted text) returns bigint language sql stable as $$
  select coalesce((select id from products where key = upper(wanted)), (select product_id from old_keys where key = upper(wanted)))
$$;
-- The keys of products removed before this were used too.
insert into old_keys (key, product_id)
  select split_part(key, '~', 1), id from products
  where removed_at is not null and split_part(key, '~', 1) not in (select key from products)
  on conflict do nothing;
