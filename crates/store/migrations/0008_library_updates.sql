-- The library an update ticket takes in, and the version of it (a Git tree) it was last started with.
alter table tickets add column takes text;
alter table tickets add column takes_tree text;
