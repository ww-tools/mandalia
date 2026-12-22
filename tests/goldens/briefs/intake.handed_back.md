# Draft a request for app

Someone who may not program wrote /in/request.md. Turn it into requests this project can check. The project is at /workspace, read-only. /in/project.json lists its checks, its named tasks and its open requests.

## Return
Write /out/result.json, one of:
- { "outcome": "draft", "requests": [ { "title", "plain_summary", "body", "criteria", "effort", "after" } ] }
- { "outcome": "ask", "questions": [ { "text", "options", "recommended", "reversible", "effects" } ] }

A criterion is one of: { "kind": "command", "run", "says" }, { "kind": "test", "selector", "says" }, { "kind": "artifact", "name", "shows" }, { "kind": "judgement", "text" }.

The factory checks these before the person sees your draft:
- Each request has a `command` or `test` criterion, and each `command` runs in this project today.
- `says` states the same condition as one plain sentence.
- One request is one change a reviewer can read in one sitting. Split a larger job in order, with `after` naming the earlier requests by position.
- A request that is already open is not drafted again.

Write `plain_summary`, `says` and `effects` (what each option does) for the person who asked: no file names, no code.
Ask only what reading the project cannot settle and what would change the result. Prefer a draft with a stated assumption to a question.

## Handed back
The last result was refused. Fix exactly this:
- `plain_summary` holds code

## Project notes
Prices are in cents.

===== /in/request.md
I want to see the total.

===== /in/project.json
{
  "checks": [
    {
      "id": "types",
      "run": "npm run types",
      "stage": "fast"
    },
    {
      "id": "tests",
      "run": "npm test",
      "stage": "full"
    }
  ],
  "named_tasks": [
    {
      "id": "seed",
      "run": "npm run seed"
    }
  ],
  "open_requests": [
    {
      "id": "APP-3",
      "title": "Sort the basket"
    }
  ]
}
