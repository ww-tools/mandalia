-- Publishing only the package: the person's choice and the repository mandalia made for it, and for
-- each sent number where it is when that is not the product's own repository. A number that was sent
-- again after a change of way is in both.
alter table products add column publish_alone boolean not null default false, add column package_id bigint, add column package_repo text;
alter table releases add column package_repo text, add column package_also boolean not null default false;
