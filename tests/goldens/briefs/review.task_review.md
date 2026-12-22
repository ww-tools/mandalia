# Review APP-7: Show the total

You are judging a document, not a change. Find what is wrong with it, with proof. You do not fix it.

## What was asked
The basket page shows what everything costs.

## Done means
1. [command] npm test: The tests pass. -> for you to judge
2. [test] basket.total: The total adds up. -> for you to judge
3. [artifact] basket.png: the total under the list -> for you to judge
4. [judgement] The words are easy to read. -> for you to judge

## The document
- /in/report.md
The project is at /workspace, read-only, for reference.

## Return
Write /out/result.json:
{ "findings": [ { "kind", "blocking", "file", "line", "claim", "evidence", "class" } ] }
- `kind`: defect | missing_test | criterion_unmet | evidence_missing | scope | note
- A blocking finding needs `evidence`, with `file` and `line`, or a `$ command` line and its output in it. Else it is a note.
- Report what should be fixed before this is published. An empty list is a valid answer.
- `class`: a short name such as `lock-across-await`; reuse a known one: - none
- Tools already decide these, so do not report them: unused-import

## Project notes
Prices are in cents.

===== /in/diff.patch
+total


===== /in/findings.json
[]
