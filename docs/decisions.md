# Where the build differs from the specification

| What | Specification | Built | Why |
| --- | --- | --- | --- |
| Actions on Docker and Git | an `effects` table | rows in `attempts` | A step's row is written before it runs, its container has a fixed name, and it ends once. A second table would say the same. A test kills the engine in every step. |
| Waits | a `waits` table | `tickets.hold_until`, `questions.default_at`, step limits | Every wait already has a time and a next action on the row it belongs to. |
| Running products | an image built for each | the step image with the checked files mounted read-only | What was checked is exactly what runs, and a release takes a second. |
| Health check before merging | in the merge step | the last check | Same moment, one place. |
| Docker library | a Rust client | the `docker` program | Less code, and its errors are ones people can look up. |
| Crate `core` | `core` | `domain` | `core` is a name of the Rust language. |
| Sprints | milestones or sprints | milestones | One idea for the same thing. |

## Not built yet

| What | Note |
| --- | --- |
| A new test must fail on main | A named test must exist and pass; that it fails without the change is not checked. |
| A check that also fails on main is main's fault | Main only moves after passing, so this can come only from changes made by hand. |
| A finding seen twice files a ticket for a check | |
| Publishing websites and artifacts | The button says so. |
| One-click update | Needs a public place for releases. |
