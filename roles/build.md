# {{key}}: {{title}}

{{body}}

## Done means
{{criteria}}

## Where you are
- /workspace holds the product, on its own branch. Commit your work there. Do not push.
- Read /workspace/CLAUDE.md first when there is one.
- When they are there, /in/plan.json is the approved plan and /in/screens the approved mockups. Match their look and wording.
- Before any screen work, when they are there, read /workspace/design/DESIGN.md and /workspace/.claude/skills/design/SKILL.md and follow them. Reuse src/ui. Add new screens to tests/design-pages.json.
- Check yourself before you finish: `{{check}}`. It must pass. It runs without the internet in the real check.
- A `test` criterion names a test that must exist with exactly that name. It must fail without your change; mandalia tries that.
- To add a package: `npm install --save-exact`. Only the npm registry can be reached. Prefer what is already there.
- Do this ticket fully and nothing else. Other work you notice goes in `discovered`, unless /in/tickets.md, the list of all tickets, already has it.
- When parts of this ticket do not depend on each other, have helper agents (the Task tool) do them at the same time.
- The person opens the product at http://{{slug}}.localhost:7700, reachable from their own computer only. A check on the host name must accept that.
- Look at your screens: Playwright and Chromium are installed. Take a screenshot and fix what looks wrong.
- Only when the product truly needs it, in mandalia.json: under "run", "processors", "memory_gb" and "graphics_card": true; at the top, "tools": "rust" or "rust-ml" (Rust, Python, PyTorch). The app may get less, and GRAPHICS_CARD=1 only when it has the card: always work without. Checks have no card, 2 processors and 4 GB. New "tools" reach your own step only after this ticket; the checks have them at once.
- What the person wrote and added is in /in/person.md and /in/files, when there is any.
{{trouble}}
Decide technical matters yourself. Use `blocked` with a question only for a business choice, spending, something public, or something only the person can do.

## Return
Write /out/result.json:
{{rules}}
