# Performance hunt

A hunt goes on in rounds. Each measures a product and files what is slow as tickets, which then have to prove their win. No screen of its own; which products mandalia hunts by itself is under Settings, Work hours.

## What is there
- Start by the person: `mandalia product hunt KEY` or `POST /api/v1/products/{key}/hunt`. Refused without a finished version (`no_version`) and while a hunt is going on (`busy`); one that mandalia started becomes the person's instead (`Store::start_hunt`), so it goes on at any hour.
- Start by itself (MAND-167): `Engine::hunt_by_itself`, from the beat, in the hours for performance hunts; `Store::next_to_hunt` chooses the product. Its rows have `by_hand = false`: their rounds keep to the hours, and only one of them is measured at a time. The person's switch a product is `products.hunts_itself` (`PATCH /api/v1/products/{key}`); off also stops such a hunt of it, and so does choosing "Never" (`keep_hunting`).
- Stop: `mandalia product hunt KEY --stop` or `DELETE` on the same path (`not_hunting` when none goes on).
- Rounds: `Engine::keep_hunting`, at every beat, starts the next one or ends the hunt once no ticket of the last will be worked on without the person (`goes_on` in `domain/src/tickets.rs`). The limits are `HUNT_ROUNDS` and `HUNT_DRY_ROUNDS` in `domain/src/results.rs`. A round after the first lets the product's ready tickets go first (`tick.rs`). The end is one event, `product.hunt_over`, worded in `web/src/words/events.ts`.
- The round: a row of `hunts` (a hunt is going on while one has no `closed_at`); its step is `StepKind::Hunt` (`engine/src/hunt.rs`, brief `roles/hunt.md`), on a copy of main under `runs/<attempt>/product` that is removed with the step. What it found is in `hunt_findings`, filed or not (`store/src/hunts.rs`).
- The answer and its limits: `HuntAnswer` in `domain/src/results.rs`. Measuring helper in the step: `images/step/measure.mjs`.
- The result: tickets in To do, labelled `10WH`. The product's events say that a round was asked for and how many tickets it brought.
- Building such a ticket (`Store::from_hunt`): the builder also gets `roles/measure.md` and answers `measured` (`Measured` in `domain/src/results.rs`). `Engine::weigh` keeps it in `hunt_findings.measured` and drops the ticket ("Measured, and it did not make it faster."), sends it back (worse, or high risk) or lets it go on. The reviewer gets `roles/measure-review.md` and measures again against main.
- "Before" is main without the ticket's change: once it was merged and is back for a repair (the version did not start), main from before its first merge (`Store::main_before`). From then on it is never dropped, only sent back or set aside, and its numbers change only when a repair goes on.
- Where the numbers show: a finished ticket's "What changed" (`speed` in `pages/ticket/LoadedTicket.tsx`), and the top of its pull request (`hunted` in `release/github.mjs`). A ticket added by hand with the label `10WH` is an ordinary one.

## Trying it
What a later round is told: `so_far` in `engine/src/hunt.rs`. A dropped finding is filed again only when measured anew (`repeats`, `measured_anew`).
The sentences about a hunt are on the product's page under what happened.
The sentence on the ticket's page: `npx playwright test hunt.spec.ts` in `web/`, or on the mock server `POST /test/measured {"key": "PDF-1", "measured": {…}}`, then `/ticket/PDF-1`. The rest:
It needs a whole instance, so Playwright alone cannot: the scenario "a performance hunt files what it measured as ranked tickets" (`tests/scenarios.mjs`). The stand-in finds something only where a ticket's title says `SPEEDUP`. Without Docker: `sh tools/database-tests.sh --sealed hunt`.

## What easily goes wrong
- "Changed since its last hunt" is `released_commit` against `hunts.running`, kept when the hunt ends; for mandalia itself, whose commit the engine does not release, a finished version after the hunt.
- A round of mandalia's own hunt that rests after trouble lets one other product begin, so two can be open. `own_round_due` picks which is measured.
- An engine test whose finished product meets hunt hours "Any time" now gets a hunt by itself.
- A round stays open until its step gave an answer, or failed for good (a second refused answer, too long, six troubles in a row). It waits through the usage limit, a pause and a restart. Stopping does not end a step that is measuring.
- Removing a product ends its hunt in the same step (`Store::remove_product`), and rounds are read through `ROUNDS` (`store/src/hunts.rs`), which leaves removed products out. A round left open is said to wait on every page, and is tried again for ever (`a_removed_product_takes_its_hunt_along`).
- Rows of `hunts` are rounds, not hunts: a hunt's rounds are those from the last with `round = 1` on.
- A round that files nothing is over at once, so two empty ones end a hunt within minutes.
- A library's ticket covers a finding too: the hunter is given those boards in `/in/tickets.md`. Without them each round files the same work there again.
- A finding that breaks a rule is left out alone and noted in `hunts.note`; only an answer of the wrong shape is handed back.
