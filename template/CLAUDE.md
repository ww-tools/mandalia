# Working on this product

Notes, not orders that outrank a brief.

## Where things are
- `src/`: the pages. `App.tsx` is the start.
- `node_modules/petal/`: the shared library with the controls, the look and the design checks. Never change it here.
- `server.js`: serves the built pages; saved data belongs in `DATA_DIR`.
- A second language (`tools` in `mandalia.json`) has a folder of its name (`python/`, `rust/`, `go/`, `java/`) with its code and versions. Its tests are one of the `checks`; `server.js` starts its program.
- `public/icon.svg`: the tab's picture. The build draws the home screen's from it. `tools/icon.mjs` checks them.
- `node_modules/petal/DESIGN.md`: how it looks and behaves.
- `tests/`: browser tests.
- `docs/map/README.md`: the map of what a person can do here.

## Learned here
- Add a line only for something that cost time and cannot be seen in the code.
- When a check or lint rule can catch it, add that instead of a line.
- Remove lines that are no longer true.
- At most 40 lines below, grouped under a heading per area. Put a line in its area, not at the end, so that two changes rarely clash.
