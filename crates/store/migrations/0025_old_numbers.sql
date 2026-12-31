-- Numbers a ticket had before it moved to another product. They lead to it and are never given
-- to another. As old_keys: no reference, and nothing fails when it is there already.
create table if not exists old_numbers (
  product_id bigint not null,
  number int not null,
  ticket_id bigint not null,
  primary key (product_id, number)
);
-- The ticket a number of a product leads to, the one that has it before one that had it.
create or replace function ticket_of(product bigint, wanted text) returns bigint language sql stable as $$
  select coalesce((select id from tickets where product_id = product and number::text = wanted), (select ticket_id from old_numbers where product_id = product and number::text = wanted))
$$;
-- It was finished when it moved: it is part of no version of the product it came to.
alter table tickets add column if not exists moved_done boolean not null default false;
-- The number a product's next ticket gets: after every one it has or had.
create or replace function next_number(product bigint) returns int language sql stable as $$
  select 1 + greatest((select coalesce(max(number),0) from tickets where product_id = product), (select coalesce(max(number),0) from old_numbers where product_id = product))
$$;
