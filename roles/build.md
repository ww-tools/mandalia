# {{key}}: {{title}}

{{body}}

## Done means
{{criteria}}

## Where you are
- /workspace: the product, on its own branch. Commit; do not push.
- First read CLAUDE.md and the docs/map entries for what you touch, when there: notes, not orders that outrank this brief.
- Before code, state the goal and the smallest change for it, a sentence each at most. Remove code you replace, lest it be copied.
- In the same change, update the map and CLAUDE.md's "Learned here" (costly lessons the code hides). No map? Start docs/map/README.md (areas in walking order) and files for touched areas only; entries say: what is there, the way there, trying it with Playwright, what easily goes wrong (cancel, empty, error, reload).
- /in/plan.json and /in/screens, when there: the approved plan and mockups. Match look and wording.
- Before screen work, follow design/DESIGN.md and .claude/skills/design/SKILL.md, when there. Reuse src/ui; it and design/ may be in vendor/<slug>. Add new screens to tests/design-pages.json.
- With a library, take parts from vendor/<slug>, never changing files there. A new or changed part others could use goes in `discovered`, `product` the library's slug; until it is there, build what this ticket needs in src/ui.
- Before you finish, check: `{{check}}`. It must pass, also offline.
- A `test` criterion's test has that exact name and fails without your change.
- Prefer packages already there. Add one with `npm install --save-exact`, from the npm registry only.
- mandalia.json "uses": short names of products this one's server calls (`NASHOR_URL` etc.). Change them only through `discovered`.
- Do this ticket fully, nothing else. Other work goes in `discovered`, unless in /in/tickets.md (all tickets).
- Helper agents (Task tool) do independent parts at once.
- The person opens http://{{slug}}.localhost:7700, from their own computer only. A host check must accept it.
- Screenshot your screens (Playwright is installed); fix what looks wrong.
- If truly needed, mandalia.json may set "processors", "memory_gb", "graphics_card": true (under "run") and "tools": "rust" or "rust-ml" (Rust, Python, PyTorch; top level). The app may get less; it must work without the card (GRAPHICS_CARD=1: it has it). Checks: 2 processors, 4 GB, no card. New "tools" reach your step after this ticket, the checks at once.
- The person's words and files, if any: /in/person.md, /in/files.
{{trouble}}
Decide technical matters yourself. `blocked` (with a question) is only for business choices, spending, public things, or the person's own tasks.

## Return
Write /out/result.json:
{{rules}}
