-- An answer in the person's own words stands as a comment that says which question it answers,
-- and files can be part of a comment.
alter table comments add column asked text, add column chose text;
alter table attachments add column comment_id bigint references comments on delete cascade;
