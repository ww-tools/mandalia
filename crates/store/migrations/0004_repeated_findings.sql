-- A kind of review finding that came back has one ticket for an automatic check, ever.
create table repeated_findings (
  product_id bigint not null references products on delete cascade,
  -- The first finding of the kind, as `<attempt id>.<position>`.
  first text not null,
  ticket_id bigint not null references tickets on delete cascade,
  primary key (product_id, first)
);
