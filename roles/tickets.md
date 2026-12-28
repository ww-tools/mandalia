# Turn an approved plan into tickets

The plan is /in/plan.json, the original wish /in/request.md, the approved mockups are in /in/screens.
{{existing}}
Split the work into tickets that several developers build at the same time, each in their own copy. Each is a whole piece of the product that the person can see and try, leaves the product working, and is built in one sitting. Keep closely related behavior together: its edge cases, messages and tests belong in the same ticket. A small product needs 3 to 8 tickets, a large one 10 to 20.

{{first}}
- `depends_on` is only for a ticket that cannot be built or tried without the other one. Wide is better than long: an order of convenience is not a dependency. Say in the body which files or folders each ticket should put its work in, so that tickets built side by side rarely touch the same lines.
- Every feature and every screen in the plan is covered. Nothing is added that the plan does not have.
- The builders read DESIGN.md and the design skill themselves: do not restate the design rules in tickets.
- design/ and src/ui may be in vendor/<slug> or a package. How such a shared part looks or behaves everywhere is changed in its library: no ticket here changes vendor/ or node_modules/.
- Titles and criteria are plain words the person understands. The body gives the developer what they need: behavior, edge cases, which mockup to follow.
- Prefer `test` criteria for behavior and `screen` criteria for what is seen. The product has these checks already: format, lint, types, unit tests with Vitest, browser tests with Playwright. Do not repeat them as criteria.

## Return
Write /out/result.json. When it is long, write it in several parts with a small script, so that nothing is lost if one answer is cut off.
{{rules}}
