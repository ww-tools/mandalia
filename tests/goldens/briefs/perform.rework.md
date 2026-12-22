# APP-7: Show the total

The basket page shows what everything costs.

## Produces
report.md. Write it under /out.

## Done means
1. [command] npm test: The tests pass.
2. [test] basket.total: The total adds up.
3. [artifact] basket.png: the total under the list
4. [judgement] The words are easy to read.

## How to work here
- /workspace holds the project for reference, read-only. Nothing you do is published to it.
- Named tasks, you may run these:
  - seed: npm run seed
- Project notes:
Prices are in cents.

## Previous findings
Fix these.
- The total leaves out delivery. (src/basket.ts:12)
  Evidence: npm test
    1 failed

## Return
Write /out/result.json:
{ "outcome": "done" | "blocked" | "failed", "summary", "plain_summary", "artifacts": [...], "questions": [...], "discovered": [ { "kind", "title", "body" } ] }
- `plain_summary`: two or three sentences for the person who asked.
- `artifacts`: the names of the files you wrote under /out.

Say in `summary` what you checked and what you could not. Follow-up work goes in `discovered`, not in the document.

## Answers from the person
- Include delivery? Answer: Yes.
