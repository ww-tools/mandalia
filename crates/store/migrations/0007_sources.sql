-- The outside sites a product may reach: [{host, purpose}].
alter table products add column sources jsonb not null default '[]';
