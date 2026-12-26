-- Tickets are now built side by side, so the limit counts tickets and no longer products.
update settings set value = value - 'products_at_once' where key = 'all';
