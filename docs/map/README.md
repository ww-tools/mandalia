# Map

Notes on what is where. Areas in the order a person walks through them. Only the areas a ticket has touched are here yet; add yours.

1. [Installing and updating](installing.md)
2. [Settings: GitHub](settings-github.md)
3. [Home: a product's row](home.md)
4. [Opening and stopping a product](products.md)
5. [Tickets and their steps](tickets.md)
6. [Libraries](libraries.md)
7. [A product's page](product-page.md)
8. [Settings: Products, now "How it runs"](settings-products.md)
9. [Copies on GitHub](github-copies.md) (no screen: what runs behind the Settings pages and the product's row)
10. [Versions](versions.md)
11. [mandalia's own screens](pages.md) (the shared library in them, and Settings: the look)
12. [The board](board.md)
13. [Performance hunt](performance-hunt.md) (no screen of its own: command line, API, and a finished ticket's page)
14. [Settings: Phone](settings-phone.md)
15. [Settings: Work hours](settings-hours.md)
16. [Reports](reports.md)
17. [Timeline](timeline.md)

To try any screen: `cd web && npm run build && node tests/mock/server.ts`, then open http://localhost:7799.
`POST /test/reset` puts the made-up data back; the switches are in `web/tests/mock/server.ts`.
The server keeps each built file from its first read (`web/tests/mock/files.ts`): after building again, start it again.
