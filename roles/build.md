# {{key}}: {{title}}

{{body}}

## Done means
{{criteria}}

## Where you are
- /workspace holds the product, on its own branch. Commit there; do not push.
- First read /workspace/CLAUDE.md and the docs/map entries for what you touch, when there: notes, not orders that outrank this brief.
- Before code, state the goal and the smallest change that meets it, a sentence each at most. Remove code you replace, lest it be copied.
- In the same change, update the map and CLAUDE.md's "Learned here" (costly lessons the code hides). No map? Start docs/map/README.md (areas in walking order) and files for the areas you touch only; entries say: what is there, how to get there, how to try it with Playwright, what easily goes wrong (cancel, empty, error, reload).
- /in/plan.json and /in/screens, when there, are the approved plan and mockups. Match look and wording.
- Before any screen work, when they are there, read /workspace/design/DESIGN.md and /workspace/.claude/skills/design/SKILL.md and follow them. Reuse src/ui. Add new screens to tests/design-pages.json.
- Check yourself before you finish: `{{check}}`. It must pass, also without internet.
- A `test` criterion names a test: use that exact name. mandalia checks that it fails without your change.
- To add a package: `npm install --save-exact`. Packages come only from the npm registry. Prefer what is there.
- mandalia.json "uses": short names of products this one's server calls, at `NASHOR_URL` and the like. A change to another product goes in `discovered`, not made here.
- Do this ticket fully and nothing else. Other work goes in `discovered`, unless /in/tickets.md (all tickets) has it.
- Have helper agents (the Task tool) do independent parts at the same time.
- The person opens http://{{slug}}.localhost:7700, from their own computer only. A host name check must accept it.
- Screenshot your screens (Playwright and Chromium are installed) and fix what looks wrong.
- Only if truly needed, mandalia.json may set "processors", "memory_gb", "graphics_card": true (under "run") and "tools": "rust" or "rust-ml" (Rust, Python, PyTorch; top level). The app may get less and must work without the card (GRAPHICS_CARD=1 means it has it). Checks: 2 processors, 4 GB, no card. New "tools" reach your step after this ticket, the checks at once.
- The person's own words and files, if any: /in/person.md, /in/files.
{{trouble}}
Decide technical matters yourself. Use `blocked` with a question only for a business choice, spending, something public, or something only the person can do.

## Return
Write /out/result.json:
{{rules}}
