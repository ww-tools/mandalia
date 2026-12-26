# Where the build differs from the specification

| What | Specification | Built | Why |
| --- | --- | --- | --- |
| Actions on Docker and Git | an `effects` table | rows in `attempts` | A step's row is written before it runs, its container has a fixed name, and it ends once. A second table would say the same. A test kills the engine in every step. |
| Waits | a `waits` table | `tickets.hold_until`, `questions.default_at`, step limits | Every wait already has a time and a next action on the row it belongs to. |
| Running products | an image built for each | the step image with the checked files mounted read-only | What was checked is exactly what runs, and a release takes a second. |
| Health check before merging | in the merge step | the last check | Same moment, one place. |
| Docker library | a Rust client | the `docker` program | Less code, and its errors are ones people can look up. |
| Crate `core` | `core` | `domain` | `core` is a name of the Rust language. |
| Tickets at once | 1 in a product, 2 products | every ticket that waits for nothing, up to what the computer carries (1 to 8) | Asked for by the owner on 25 December 2026. Merging still takes turns; a ticket whose lines were changed meanwhile joins the two without it counting as a failure. |
| Work noticed while building | waits in the backlog for the person | a `sort` step looks at it: built, joined to another ticket, dropped when already done or untrue, or asked about when only the person can decide | Asked for by the owner on 26 December 2026. What the person set aside stays. Work noticed more than two steps from the plan waits for the person, so that it ends. |
| mandalia itself | built by hand | a product of its own (`MAND`): tickets are built and checked sealed with `check --sealed`; the whole-system tests and installing run outside, with `release/update.sh` | Asked for by the owner on 26 December 2026. Those tests need Docker, and handing Docker to a ticket's work would hand it the computer. |
| A new test must fail without the change | it must fail on main | after its checks pass, `check` runs the named tests once on the point where the branch left main (`git merge-base`) with the branch's test files laid over it (for Rust also the tests at the end of each source file). Only a pass counts against the work: a test that fails, is not found or does not compile there counts as failing, as do old pages that do not build. A new test that passes is handed back once, then left to the reviewer; a name that was there before goes to the reviewer at once. When the computer runs out of time or memory, the ticket goes on. | Plain main does not have the new test. A ticket whose wish other work already met must still be able to finish. |
| A check that also fails on main is main's fault | not said how | when a check of the product (one in `mandalia.json`, the install, the start) fails in `check`, the same checks run once on the version the ticket stands on, unless those files passed before. A check of the same name failing there files one repair ticket (`repairs-main`); the ticket waits for it, then takes in the new version. The repair is never excused. When the run cannot tell, the failure counts as before. | Main only moves after passing, so only changes made by hand can break it, and no ticket should climb the ladder for that. |
| When two review findings are the same | not said how | the reviewer says it: it is shown the blocking findings of other tickets of the product (the newest 60) and names the one a new finding repeats, when one automatic check could have caught both. The first of a chain stands for the kind, and each kind gets one ticket, ever. | Every review words things its own way, so comparing words does not work. |
| A ticket that fails every try | the person is asked: keep trying, make it simpler or drop it | mandalia makes it simpler by itself, once, and says so in a comment; when that fails too, the ticket is set aside in the backlog with what does not work and what was tried. Moving it to To do starts afresh, with one more simplification. Parts split from a simplified ticket are not simplified again. Open questions of this kind are settled the same way. | Asked for by the owner on 26 December 2026: it is a technical question, and a person is needed only for what they want and what only they have. |
| Tickets that wait for one that was set aside | asked about only for a dropped one | they go on waiting and nobody is asked, also for a repair of the product | mandalia cannot tell whether they could do without it, and a set-aside ticket may still be built. For a repair, building anyway would fail on the same broken check. |
| A review that runs out of time | a failure of the work, like every step that runs out of time | two after one build are not held against the work: the same work is reviewed again, and the reviewer is told. The third counts as before, and the builder is told that no fault was found. | Nobody found anything, so making a good build again, a rung higher, helps nothing. The limit keeps the ladder ending. |
| Sprints | milestones or sprints | milestones | One idea for the same thing. |

## Not built yet

| What | Note |
| --- | --- |
| Publishing Claude artifacts | The button says so. Websites go to Cloudflare Pages. |
| One-click update | Needs a public place for releases. |
