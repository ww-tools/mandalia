-- What belongs to an area, in one line. Empty until mandalia or the person writes it.
alter table components add column description text not null default '';
