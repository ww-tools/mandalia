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
| Sprints | milestones or sprints | milestones | One idea for the same thing. |
| Publishing Claude artifacts | a button that publishes them | the finished pages become one page (`images/step/one-page.mjs`; in the built script, `page-script.mjs` only puts pictures, fonts, sounds and films in where their names stand), the browser of the step image then opens that page without a network (`images/step/open-page.mjs`) and refuses it with the reason when it asks for a missing file, a server, another file or something from elsewhere, or shows nothing, and Claude Code 2.1.358 runs once, with Haiku, to publish it with its `Artifact` tool. **Not yet tried with a real account.** | What a page loads cannot be read from its script: an address can come from a function, a list or a property, and every rule about the script's text let another form through or refused a good page. So the page is opened, scrolled to its end and each visible button (at most 30) pressed once, in at most 25 seconds. **The limit:** what the page only asks for after more steps than that, or after typing, is not found; the build brief (`brief::ARTIFACT`) tells the builder not to load anything from elsewhere, and this gap is not to be closed with rules about the script's text. Publishing itself was read from the program and tried against a stand-in server on this computer, never against Claude: the tool is there with `-p` only with `CLAUDE_CODE_ARTIFACT=1` and without `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`, so this run alone changes these. Publishing is refused without `Read`, so the run has it for the one page only, with `dontAsk` and `/claude` denied. |

## Not built yet

| What | Note |
| --- | --- |
| A check that also fails on main is main's fault | Main only moves after passing, so this can come only from changes made by hand. |
| A finding seen twice files a ticket for a check | |
| One-click update | Needs a public place for releases. |
