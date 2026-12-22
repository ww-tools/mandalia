# [[request]]{{request_id}}: [[/request]]{{title}}

{{body}}

## Done means
{{criteria}}

## How to work here
- Workspace: /workspace[[request]] on branch {{branch}}[[/request]]. Commit your work. Do not push.
- Change what this request needs. Other work you find goes in `discovered`.
- Check before you finish: {{checks}}
{{tasks}}{{project_notes}}[[conflict]]
## Conflict with main
Main changed the same lines. The merge is in /workspace with its conflicts marked. Solve them, keep what both sides meant, and commit.
[[/conflict]][[rework]]
## Previous findings
Fix these. They are also in /in/findings.json.
{{previous_findings}}
[[/rework]]
## Return
Write /out/result.json:
{ "outcome": "done" | "blocked" | "failed", "summary", "plain_summary", "evidence": [ { "claim", "command", "output" } ], "questions": [...], "discovered": [ { "kind", "title", "body" } ] }
- `plain_summary`: two or three sentences for someone who does not read code: what is different now and how to see it.
- `evidence`: for each "done means" line, the command you ran and what it printed.
- A question is { "text", "options", "recommended", "reversible", "effects" }: at least two options, the position of the one you recommend, and what each option does.

Decide procedural matters yourself and say what you decided in `summary`. Ask a question only for a business decision, spending, anything public, or something only a person can do.
