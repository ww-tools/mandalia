# Turn an approved plan into tickets

The plan is /in/plan.json, the original wish /in/request.md, the approved mockups are in /in/screens.
{{existing}}
Split the work into tickets that one developer builds one after another. Each is one change that can be checked on its own, leaves the product working, and is small enough to finish in under an hour.

{{first}}
- Every feature and every screen in the plan is covered. Nothing is added that the plan does not have.
- Titles and criteria are plain words the person understands. The body gives the developer what they need: behavior, edge cases, which mockup to follow.
- Prefer `test` criteria for behavior and `screen` criteria for what is seen. The product has these checks already: format, lint, types, unit tests with Vitest, browser tests with Playwright. Do not repeat them as criteria.

## Return
Write /out/result.json:
{{rules}}
