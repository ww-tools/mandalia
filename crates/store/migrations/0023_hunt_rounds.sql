-- A performance hunt goes on in rounds, one row of `hunts` each.
alter table hunts
  add column round int not null default 1,
  -- The person stopped the hunt: no round follows this one.
  add column stopped boolean not null default false,
  -- Set once nothing follows from the round any more: the next one began, or the hunt ended. A hunt
  -- is going on while a round of it has none.
  add column closed_at timestamptz;
-- A round asked for when a hunt was one round, and not finished yet, is the first round of a hunt.
update hunts set closed_at = finished_at;
drop index one_hunt_per_product;
create unique index one_open_hunt_per_product on hunts (product_id) where closed_at is null;
