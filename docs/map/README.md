# Map

Areas in the order a person walks through them. Only the areas a ticket has touched are here yet.

1. [Installing and updating](installing.md)
2. [Settings: GitHub](settings-github.md)
3. [Home: a product's row](home.md)
4. [Opening and stopping a product](products.md)
5. [Settings: Products](settings-products.md)
6. [Copies on GitHub](github-copies.md) (no screen: what runs behind the Settings pages and the product's row)

To try any screen: `cd web && npm run build && node tests/mock/server.ts`, then open http://localhost:7799.
`POST /test/reset` puts the made-up data back; the switches are in `web/tests/mock/server.ts`.
