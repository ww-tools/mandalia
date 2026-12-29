-- Where the person put a product among theirs. Empty for all until they move one, so they keep the order they
-- were made in, and a new product comes last (empty sorts after every number).
alter table products add column place integer;
