-- A repository follows its product's name. `github_given` is the name mandalia last gave it, so that
-- one the person chose on GitHub is left alone, `github_named` what the product's name asked for then,
-- and `github_old` the full names a repository had before.
alter table products add column github_given text, add column github_named text, add column github_old text[] not null default '{}';
-- Those made so far were named by a short name of the product, or that and a number. They keep their
-- name until the product is renamed.
update products p set github_given = split_part(p.github_name, '/', 2),
  github_named = coalesce(nullif(rtrim(left(trim(both '-' from regexp_replace(lower(p.name), '[^a-z0-9]+', '-', 'g')), 40), '-'), ''), p.home, p.slug)
  where p.github_id is not null and exists (
    select 1 from (select p.slug union all select p.home union all select o.slug from old_slugs o where o.product_id = p.id) had(slug)
    where split_part(p.github_name, '/', 2) in (had.slug, had.slug || '-' || substring(split_part(p.github_name, '/', 2) from '[0-9]+$')));
