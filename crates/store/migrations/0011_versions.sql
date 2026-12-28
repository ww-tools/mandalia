-- A product's releases are its versions, by number. `description` is the person's, `notes` and
-- `commit_hash` (where the tag is) are written when it is finished.
alter table releases
  add column description text not null default '',
  add column notes text not null default '',
  add column commit_hash text;
-- Since when mandalia keeps versions for a product. Work closed before belongs to no version,
-- unless the person had planned it into one.
alter table products add column versions_from timestamptz not null default now();
-- Names that are no number and hold nothing, such as "First version".
delete from releases r where r.name !~ '^\s*v?[0-9]+(\.[0-9]+){1,2}\s*$' and not exists (select 1 from tickets t where t.release_id = r.id);
-- The others are written one way, such as 0.2.0, where that leaves no two alike.
with n as (
  select id, product_id, regexp_replace(regexp_replace(name, '^\s*v?|\s+$', '', 'g'), '^([0-9]+\.[0-9]+)$', '\1.0') as clean
  from releases where name ~ '^\s*v?[0-9]+(\.[0-9]+){1,2}\s*$'
)
update releases r set name = n.clean from n
where r.id = n.id and r.name <> n.clean and (select count(*) from n m where m.product_id = n.product_id and m.clean = n.clean) = 1;
