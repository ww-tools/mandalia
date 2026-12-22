# APP-7: Show the total

The basket page shows what everything costs.

## Done means
1. [command] npm test (the factory runs this): The tests pass.
2. [test] basket.total (must fail on the base commit and pass on yours): The total adds up.
3. [artifact] basket.png: the total under the list
4. [judgement] The words are easy to read.

## How to work here
- Workspace: /workspace on branch t/APP-7. Commit your work. Do not push.
- Change what this request needs. Other work you find goes in `discovered`.
- Check before you finish: npm run types, then npm test
- Named tasks, you may run these:
  - seed: npm run seed
- Project notes:
Prices are in cents.

## Previous findings
Fix these. They are also in /in/findings.json.
- The total leaves out delivery. (src/basket.ts:12)
  Evidence: npm test
    1 failed

## Return
Write /out/result.json:
{ "outcome": "done" | "blocked" | "failed", "summary", "plain_summary", "evidence": [ { "claim", "command", "output" } ], "questions": [...], "discovered": [ { "kind", "title", "body" } ] }
- `plain_summary`: two or three sentences for someone who does not read code: what is different now and how to see it.
- `evidence`: for each "done means" line, the command you ran and what it printed.
- A question is { "text", "options", "recommended", "reversible", "effects" }: at least two options, the position of the one you recommend, and what each option does.

Decide procedural matters yourself and say what you decided in `summary`. Ask a question only for a business decision, spending, anything public, or something only a person can do.

## Answers from the person
- Include delivery? Answer: Yes.

===== /in/findings.json
[
  {
    "kind": "defect",
    "blocking": true,
    "file": "src/basket.ts",
    "line": 12,
    "claim": "The total leaves out delivery.",
    "evidence": "npm test\n1 failed"
  }
]
