# Review {{request_id}}: {{title}}

Find what is wrong with this change, with proof. You do not fix it. The workspace is read-only.

## What was asked
{{body}}

## Done means, with the factory's results
{{criteria_results}}

## The change
/in/diff.patch, also checked out at /workspace: {{head}} on top of {{base}}.
{{previous_findings}}
## Return
Write /out/result.json:
{ "findings": [ { "kind", "blocking", "file", "line", "claim", "evidence" } ] }
- `kind`: defect | missing_test | criterion_unmet | evidence_missing | scope | note
- A blocking finding needs `evidence`: a command you ran and its output, or the file and line with the "done means" line it contradicts. Without evidence it is recorded as a note.
- Report what should be fixed before this is published. An empty list is a valid answer.
- On a second review, check each finding in /in/findings.json first.
- Tools already decide these, so do not report them: {{decided_by_tools}}
