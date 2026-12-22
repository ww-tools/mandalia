# Diagnose [[request]]{{request_id}}: [[/request]]{{title}}

This request has failed {{failures}} times. Work out why and choose what happens next. The project is at /workspace, read-only.

## The request
{{body}}

## Done means
{{criteria}}

## What happened
/in/history.json: every attempt, with its check results, findings and cost.

## Return
Write /out/result.json with exactly one action:
- { "action": "rewrite", "why", "body", "criteria" }: the request was wrong or unclear, and this version is right. "effort" (small | standard | large) may be added.
- { "action": "split", "why", "children": [...] }: it is too large. Each child is a request as the planner drafts one.
- { "action": "environment", "what" }: the request is fine, and the project's setup or checks are broken.
- { "action": "cancel", "why" }: it should not be done.
- { "action": "park", "why", "question" }: only a person can decide. Ask with options and a recommendation.

`why` is two or three plain sentences a person will read: what the attempts had in common. A plan that repeats what already failed is not a plan.
