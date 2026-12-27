# Opening and stopping a product

- What: each product has its app in a container on a network of its own (`crates/engine/src/products.rs`); steps, and used products beside them, have their own too (`steps.rs`, `uses.rs`). All are made in `docker.rs`.
- Get there: the board; a finished product has buttons to open, stop and start it.
- Try with Playwright: on a scripted instance (`tests/up.sh NAME PORT scripted`), make a product, wait until it runs, stop it and start it.
- Goes wrong: a product that could not be started is put back to stopped and the reason is shown. When Docker has no free address left for a network, the reason says to stop a product or remove unused Docker networks. A network that is there is reused as it is. A network holds its range until it is removed, so whatever gives up a product's app (stop, failed start, three crashes, removal) removes both with `close`.
