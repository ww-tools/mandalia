# Review APP-7: Show the total

Find what is wrong with this change, with proof. You do not fix it. The workspace is read-only.

## What was asked
The basket page shows what everything costs.

## Done means, with the factory's results
1. [command] npm test (the factory runs this): The tests pass. -> passed
2. [test] basket.total (must fail on the base commit and pass on the change): The total adds up. -> failed: 1 failed
3. [artifact] basket.png: the total under the list -> for you to judge
4. [judgement] The words are easy to read. -> for you to judge

## The change
/in/diff.patch, also checked out at /workspace: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb on top of aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.

## Found last time
Check these first (also in /in/findings.json).
- The total leaves out delivery. (src/basket.ts:12)
  Evidence: npm test
    1 failed

## Return
Write /out/result.json:
{ "findings": [ { "kind", "blocking", "file", "line", "claim", "evidence", "class" } ] }
- `kind`: defect | missing_test | criterion_unmet | evidence_missing | scope | note
- A blocking finding needs `evidence`, with `file` and `line`, or a `$ command` line and its output in it. Else it is a note.
- Report what should be fixed before this is published. An empty list is a valid answer.
- `class`: a short name such as `lock-across-await`; reuse a known one: - none
- Tools already decide these, so do not report them: unused-import

## Answers from the person
- Include delivery? Answer: Yes.

## Project notes
Prices are in cents.

===== /in/diff.patch
+total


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
