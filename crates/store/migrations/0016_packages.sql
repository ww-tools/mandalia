-- A library given out as a package: the person's yes to publishing it and what stopped that, and for
-- each of its versions the folder it holds, the file's checksum and when that was published.
-- `package_only`: a number a change got for the package alone. It is no version of the person's plan.
alter table products add column publish_package boolean not null default false, add column publish_note text;
alter table releases add column package_only boolean not null default false, add column package_tree text, add column package_sha256 text, add column package_sent_at timestamptz;
-- The person said yes for Petal on 28 December 2026, and for Petal only (MAND-114).
update products set publish_package = true where slug = 'petal' and github_name = 'ww-tools/petal';
