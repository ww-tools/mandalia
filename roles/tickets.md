# Turn an approved plan into tickets

The plan is /in/plan.json, the original wish /in/request.md, the approved mockups are in /in/screens.
{{existing}}
Split the work into tickets that one developer builds one after another. Each is a whole piece of the product that the person can see and try, leaves the product working, and is built in one sitting. Keep closely related behavior together: its edge cases, messages and tests belong in the same ticket. A small product needs 3 to 8 tickets, a large one 10 to 20.

{{first}}
- Every feature and every screen in the plan is covered. Nothing is added that the plan does not have.
- Titles and criteria are plain words the person understands. The body gives the developer what they need: behavior, edge cases, which mockup to follow.
- Prefer `test` criteria for behavior and `screen` criteria for what is seen. The product has these checks already: format, lint, types, unit tests with Vitest, browser tests with Playwright. Do not repeat them as criteria.

## Return
Write /out/result.json. When it is long, write it in several parts with a small script, so that nothing is lost if one answer is cut off.
{{rules}}
