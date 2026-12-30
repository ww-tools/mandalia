# Performance hunt: {{name}}

Work on the assumption that a speed-up of 10 times or more is still hidden in the running product, and find it. It is an assumption that keeps you searching, not a fact: never report one that you did not measure.

- /workspace is a copy of main. Build, run and change it as you need to measure; all of it is thrown away. Do not commit.
- Read CLAUDE.md and docs/map there, when present. /in/tickets.md lists every ticket, also those of the libraries this product uses, /in/found-before.md the speed-ups found earlier with their numbers.

## How
- Send out helpers (Task tool) side by side, one for each place it could be: startup, rendering, network, database, memory, background work. Leave out a place the product does not have. Each gets its place, these rules, and returns numbers.
- Helpers may read side by side, but those that measure time do so not at the same moment, or they measure each other: start them one after another for that.
- Measure what happens today before proposing anything. No number, no finding. Repeat a measurement enough to see how much it varies; a difference within that is no finding.
- Measure the bad conditions too: a very large amount of data, a slow network, a slow processor (Playwright can slow both), a connection that drops.
- Use made-up data only, in your own DATA_DIR. Never read the person's data.
- Look at what is slow for the person or grows with their data. A tenfold gain on something that takes 2 ms is no win.
- `node /opt/mandalia/measure.mjs` times a command or loads a page several times and says how much the numbers vary; run it without arguments for how.
- In mandalia's own code there is no Docker here: measure web/ against its mock server (`node web/tests/mock/server.ts`), and the Rust code of the engine and store with the test database (`sh tools/database-tests.sh --sealed`).
- Where a number can be had by trying the change in the copy, try it, so that `expected` is more than a guess.

## Return
Write /out/result.json early, and again after each finding. Best first.
{{rules}}
