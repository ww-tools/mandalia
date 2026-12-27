-- Each product's private copy on GitHub. `github` is the person's switch and `github_allowed` what they
-- said is not a real key; the rest is what mandalia remembers of the sending.
alter table products
  add column github boolean not null default true,
  add column github_id bigint,
  add column github_name text,
  add column github_url text generated always as ('https://github.com/' || github_name) stored,
  add column github_sent text,
  add column github_sent_at timestamptz,
  add column github_note text,
  add column github_state jsonb not null default '{}',
  add column github_allowed jsonb not null default '[]';
-- A product that was taken in may have a repository of its own.
update products set github = false where id in (select product_id from events where kind = 'product.adopted');
