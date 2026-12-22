# {{request_id}}: {{title}}

{{body}}

## Done means
{{criteria}}

## How to work here
- Workspace: /workspace on branch {{branch}}. Commit your work. Do not push.
- Change what this request needs. Other work you find goes in `discovered`.
- Check before you finish: {{checks}}
- Named tasks you may run: {{tasks}}
{{project_notes}}
{{previous_findings}}
On rework, /in/findings.json lists what to fix.
## Return
Write /out/result.json:
{ "outcome": "done" | "blocked" | "failed", "summary", "plain_summary", "evidence": [ { "claim", "command", "output" } ], "questions": [...], "discovered": [ { "kind", "title", "body" } ] }
- `plain_summary`: two or three sentences for someone who does not read code: what is different now and how to see it.
- `evidence`: for each "done means" line, the command you ran and what it printed.
- A question is { "text", "options", "recommended", "reversible" }: at least two options and the position of the one you recommend.

Decide procedural matters yourself and say what you decided in `summary`. Ask a question only for a business decision, spending, anything public, or something only a person can do.
