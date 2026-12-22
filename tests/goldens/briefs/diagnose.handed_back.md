# Diagnose APP-7: Show the total

This request has failed 3 times. Work out why and choose what happens next. The project is at /workspace, read-only.

## The request
The basket page shows what everything costs.

## Done means
1. [command] npm test (the factory runs this): The tests pass.
2. [test] basket.total (must fail on the base commit and pass on the change): The total adds up.
3. [artifact] basket.png: the total under the list
4. [judgement] The words are easy to read.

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

## Handed back
The last result was refused. Fix exactly this:
- `plain_summary` holds code

## Project notes
Prices are in cents.

===== /in/history.json
[
  {
    "step": "implement",
    "profile": null,
    "outcome": null,
    "refused": [],
    "checks": [],
    "findings": [
      {
        "kind": "defect",
        "blocking": true,
        "file": "src/basket.ts",
        "line": 12,
        "claim": "The total leaves out delivery.",
        "evidence": "npm test\n1 failed"
      }
    ],
    "cost": 0
  }
]
