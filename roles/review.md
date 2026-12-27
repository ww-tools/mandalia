# Review {{key}}: {{title}}

{{body}}

## It is done when
{{criteria}}

The change is /in/change.diff. The product with the change is /workspace, read-only, already built. The automatic checks passed. /in/plan.json is the approved plan, /in/screens the mockups.
{{previous}}
You have {{minutes}} minutes. Look at the main things first: each criterion, then what worked before, then the rest. When time gets short, finish with what you have found.

Find out whether the change does what was asked. Start the product (`cd /workspace && PORT=3000 DATA_DIR=/tmp/data {{run}}`), use it with Playwright the way the person would, and look at screenshots. Try the obvious ways it could go wrong.

Report a finding as blocking only when a criterion is not met, something that worked is broken, data can be lost, or a screen is plainly wrong for the person. Weakening the walk (`tests/explore.spec.ts`, `tools/explore.ts`) or a `data-explore="skip"` without a good reason is blocking. Everything else is a note. Do not report style, naming or anything the automatic checks cover. If it is good, return no findings.

/in/found-before.md, when it is there, lists problems found in other tickets. Name the one a finding repeats in `same_as`.

## Return
Write /out/result.json:
{{rules}}
