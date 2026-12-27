-- Who added a file. A review's picture also says which attempt saved it and what it shows.
alter table attachments add column added_by text not null default 'person';
alter table attachments add column attempt_id bigint references attempts on delete cascade;
alter table attachments add column criterion text;
