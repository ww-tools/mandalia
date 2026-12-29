-- A renamed product gets a new short name. The ones it had stay its own, as old keys do.
-- What is stored on disk and in Docker keeps the first one (`home`), so renaming moves nothing.
alter table products add column if not exists home text;
-- The person's folder where it is not named like the product, and whether it is still to be moved.
alter table products add column if not exists folder text;
alter table products add column if not exists folder_due boolean not null default false;
-- The name a website is published under, which stays.
alter table products add column if not exists published_as text;
update products set published_as = slug where published_as is null and public_url is not null and kind <> 'artifact';
-- As old_keys: no reference, and nothing fails when it is there already.
create table if not exists old_slugs (
  slug text primary key,
  product_id bigint not null
);
