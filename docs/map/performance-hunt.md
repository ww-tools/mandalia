# Performance hunt

One round measures a product and files what is slow as tickets, which then have to prove their win. No screen of its own.

## What is there
- Start: `mandalia product hunt KEY` or `POST /api/v1/products/{key}/hunt`, only by the person. Refused without a finished version (`no_version`) and while a round is going on (`busy`).
- The round: a row of `hunts`; its step is `StepKind::Hunt` (`engine/src/hunt.rs`, brief `roles/hunt.md`), on a copy of main under `runs/<attempt>/product` that is removed with the step. What it found is in `hunt_findings`, filed or not (`store/src/hunts.rs`).
- The answer and its limits: `HuntAnswer` in `domain/src/results.rs`. Measuring helper in the step: `images/step/measure.mjs`.
- The result: tickets in To do, labelled `10WH`. The product's events say that a round was asked for and how many tickets it brought.
- Building such a ticket (`Store::from_hunt`): the builder also gets `roles/measure.md` and answers `measured` (`Measured` in `domain/src/results.rs`). `Engine::weigh` keeps it in `hunt_findings.measured` and drops the ticket ("Measured, and it did not make it faster."), sends it back (worse, or high risk) or lets it go on. The reviewer gets `roles/measure-review.md` and measures again against main.
- "Before" is main without the ticket's change: once it was merged and is back for a repair (the version did not start), main from before its first merge (`Store::main_before`). From then on it is never dropped, only sent back or set aside, and its numbers change only when a repair goes on.
- Where the numbers show: a finished ticket's "What changed" (`speed` in `pages/ticket/LoadedTicket.tsx`), and the top of its pull request (`hunted` in `release/github.mjs`). A ticket added by hand with the label `10WH` is an ordinary one.

## Trying it
The sentence on the ticket's page: `npx playwright test hunt.spec.ts` in `web/`, or on the mock server `POST /test/measured {"key": "PDF-1", "measured": {…}}`, then `/ticket/PDF-1`. The rest:
It needs a whole instance, so Playwright alone cannot: the scenario "a performance hunt files what it measured as ranked tickets" (`tests/scenarios.mjs`). The stand-in finds something only where a ticket's title says `SPEEDUP`. Without Docker: `sh tools/database-tests.sh --sealed hunt`.

## What easily goes wrong
- A round stays open until its step gave an answer, or failed for good (a second refused answer, too long, six troubles in a row). It waits through the usage limit, a pause and a restart. There is no way to cancel one.
- A library's ticket covers a finding too: the hunter is given those boards in `/in/tickets.md`. Without them each round files the same work there again.
- A finding that breaks a rule is left out alone and noted in `hunts.note`; only an answer of the wrong shape is handed back.
