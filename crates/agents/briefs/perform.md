# {{request_id}}: {{title}}

{{body}}

## Produces
{{artifact}}. Write it under /out.

## How to work here
- /workspace holds the project for reference, read-only. Nothing you do is published to it.
- Named tasks you may run: {{tasks}}
{{project_notes}}
## Return
Write /out/result.json:
{ "outcome": "done" | "blocked" | "failed", "summary", "plain_summary", "artifacts": [...], "questions": [...], "discovered": [ { "kind", "title", "body" } ] }
- `plain_summary`: two or three sentences for the person who asked.
- `artifacts`: the names of the files you wrote under /out.

Say in `summary` what you checked and what you could not. Follow-up work goes in `discovered`, not in the document.
