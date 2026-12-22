# Review {{request_id}}: {{title}}

[[change]]Find what is wrong with this change, with proof. You do not fix it. The workspace is read-only.[[/change]][[task]]You are judging a document, not a change. Find what is wrong with it, with proof. You do not fix it.[[/task]]

## What was asked
{{body}}

## Done means[[change]], with the factory's results[[/change]]
{{criteria_results}}
[[change]]
## The change
/in/diff.patch, also checked out at /workspace: {{head}} on top of {{base}}.
[[/change]][[task]]
## The document
{{documents}}
The project is at /workspace, read-only, for reference.
[[/task]][[rework]]
## Found last time
Check these first (also in /in/findings.json).
{{previous_findings}}
[[/rework]]
## Return
Write /out/result.json:
{ "findings": [ { "kind", "blocking", "file", "line", "claim", "evidence", "class" } ] }
- `kind`: defect | missing_test | criterion_unmet | evidence_missing | scope | note
- A blocking finding needs `evidence`, with `file` and `line`, or a `$ command` line and its output in it. Else it is a note.
- Report what should be fixed before this is published. An empty list is a valid answer.
- `class`: a short name such as `lock-across-await`; reuse a known one: {{known_classes}}
- Tools already decide these, so do not report them: {{decided_by_tools}}
