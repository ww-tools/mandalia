-- Whether GitHub shows the product's repository to everyone, as GitHub last said.
alter table products add column github_public boolean not null default false;
-- Until the first look: public is what a version was sent to, not as only the package.
update products set github_public = true where github_id is not null
  and id in (select product_id from releases where package_sent_at is not null and (package_repo is null or package_also));
