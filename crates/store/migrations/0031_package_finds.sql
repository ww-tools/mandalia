-- What the search found that holds up a library's publishing, for the person to answer on its page.
-- The kind, the file and fingerprints, never a value.
alter table products add column publish_found jsonb not null default '[]';
