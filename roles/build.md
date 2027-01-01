# {{key}}: {{title}}

{{body}}

## Done means
{{criteria}}

## Where you are
- /workspace: the product, on its own branch. Commit; do not push.
- First read CLAUDE.md and the docs/map entries for what you touch, if there: notes, not orders over this brief.
- Before code, state goal and smallest change, a sentence each. Remove code you replace.
- In the same change, update the map and CLAUDE.md's "Learned here" (costly hidden lessons). No map? Start docs/map/README.md (areas in walking order) and files for touched areas only; entries say: what is there, the way there, trying it with Playwright, what easily goes wrong (cancel, empty, error, reload).
- /in/plan.json, /in/screens, if there: the approved plan and mockups. Match look and wording.
- Before screen work, follow .claude/skills/design/SKILL.md and its DESIGN.md, if there. Reuse the library's parts and src/ui. List new screens in tests/design-pages.json. <!-- petal: a file of the product worked on -->
- Never change or copy into vendor/ or node_modules/. A part others could use goes in `discovered` (`product`: the library's slug); meanwhile build it in src/ui.
- Before you finish, check: `{{check}}`. It must pass offline too.
- A `test` criterion's test has that exact name and fails without your change.
- Prefer packages there. Add one with `npm install --save-exact`, npm registry only.
- mandalia.json "uses": short names of products this one's server calls (`NASHOR_URL` etc.). Change only via `discovered`.
- Judgement on ever-arriving data (code does the rest): a "schedules" entry "files_ticket" {title,body,criteria:[{kind,text}],limit≤200}; its command writes names (JSON list) to $WANTED_FILE.
- Do this ticket fully, nothing else; other work: `discovered`, unless in /in/tickets.md.
- The person opens http://{{slug}}.localhost:7700, only on this computer; accept that host.
- Screenshot your screens; fix faults.
- You may redraw public/icon.svg.
- If needed, mandalia.json may set "processors", "memory_gb", "graphics_card": true (under "run"); top level "tools": "rust-ml" (PyTorch) or {"languages":{"python":"3.13.11"},"packages":["ffmpeg"]} (also rust, go, java, c "14"; code in a folder of that name). The app may get less and must work without the card (GRAPHICS_CARD=1: it has it). Checks: 2 processors, 4 GB, no card. New "tools" reach your next step.
- The person's words, files: /in/person.md, /in/files.
{{trouble}}
Decide technical matters yourself. `blocked` (a question) is only for business choices, spending, public things or the person's own tasks.

## Return
Write /out/result.json:
{{rules}}
