# HTTP API

Base `/api/v1`, JSON. Types named below are generated from Rust into `web/src/api/types`.
Errors: status 4xx/5xx with `{ "code", "message", "fix" }`; `message` can be shown to a person.
Write calls accept an `Idempotency-Key` header. No session: `401` with code `no_session`.
`{key}` is a product key (`PDF`), `{ticket}` a ticket key (`PDF-12`). A key is 2 or 3 capital letters. One a product had before leads to it, and to its tickets, everywhere; answers name the one it has now. A `Product` lists the earlier ones in `old_keys`.

| Call | Body | Returns |
| --- | --- | --- |
| `GET /state` | | `State`: `{ version, settings: Settings, products: ProductCard[], questions: Question[], to_try: MilestoneRow[], problems: Problem[], usage: Usage[], claude: { signed_in, checked, ends_at }, publishing, github: { connected }, updating, paused_until, hours, takes_turns, apps_in_the_way, usual: { plan, build, check, review } }` (`usual` in minutes or null; `publishing` is null or `{ product, state: "preparing" \| "sign_in" \| "publishing" \| "done" \| "failed", since, link, code, message }`, where `message` is the address when done; it covers websites and Claude artifacts, and only a website has a `link` and `code` to sign in with). `updating` is null or `{ version, state: "downloading" \\| "backing_up" \\| "installing" \\| "done" \\| "failed", since, backup, message }`: mandalia's own update, and how the last one ended until it is put away. `to_try` are the finished milestones with done tickets that the person has not said they tried since they were finished. `takes_turns` is null, or the number of tickets built at once when the computer cannot carry one for each product. `apps_in_the_way` names the products whose apps are the reason that a ready ticket is not being built; empty when they are not. `hours` is `{ tickets, hunts }`, each `{ open, next, waiting, lifted_until }`: whether the work hours let it start now; when it goes on (null while open and when no hour is chosen); how much waits only because of the hours (0 while something else holds work back); and until when the person's "Work now" holds. Each `ProductCard` has `sorting`, true while mandalia sorts that product's backlog |
| `GET /stream` | | server-sent events. Every message is `{ "topic": "state" \| "tickets" \| "plan" \| "attempt", "product": number \| null, "id": number \| null }`. Fetch again what it names |
| `POST /products` | `{ idea }` | `Product` |
| `POST /products/order` | `{ ids }`: the products in the person's order | `{}`. `products` of `GET /state` stands in it; a new product, and one not named, comes after all others, and an id that is no product's is passed over. The last of two wins. It only changes what is shown: what is built first does not depend on it |
| `POST /products/adopt` | `{ folder, key, name }` | `Product`. Takes in a Git project that lies in the products folder and has a `mandalia.json`. Its copy on GitHub (`github`) is on, unless the folder has a Git remote that points to github.com, which is read now only. When the `key` is or was a product's, another is chosen from the name |
| `GET /products/{key}` | | `{ product: Product, plans: PlanRow[], milestones: MilestoneRow[], components: AreaRow[], releases: Release[], schedules: Schedule[], keys: KeyState[], events: Event[], libraries: Libraries, address, used_by: string[] }`. `keys` is one `{ name, from, saved }` for each key its sources ask for: never the key. A source with a key has `key: { name, from }`, which only a plan of kind `app` gives it; `sources` in `POST /products/{key}/sources` has none, and new words for a source keep its key. `libraries` says whether it shares a folder, which libraries its `mandalia.json` names and who uses it, each with how the copy compares (`CopyState`). A ticket that puts a library's newest version into a product names it in `takes`. `used_by` names the products that ask this one for answers while they run (`uses`). `releases` are the product's versions, highest first. `components` are its areas by name: `{ id, name, description, open, done, bugs, changed_at }`, where `open`, `done` and `bugs` (open ones) count tickets other than groups and dropped or duplicate ones, and `changed_at` is when one of those last changed |
| `GET /products/{key}/rename?name=` | | `{ address, taken, browser, folder, repository }`: what that name would change. `address` is the short name it would have, `taken` the fitting one when another product has or had it, `browser` whether it keeps something in the browser, `folder` the person's folder and whether it can be renamed now, or null, `repository` what its repository on GitHub would be called, or null when that keeps its name (switched off, a name the person gave, or nothing new asked for) |
| `PATCH /products/{key}` | `{ name?, address?, key?, internet?, publish_auto?, github?, publish_package?, package_only?, package_fine? }` | `Product`. A new `name` gives a new short name (`slug`) when that one is free; `address` is the short name the person was shown, and when it would now be another the rename is refused with `address_changed`. The ones it had are in `old_slugs`. A `key` another product has or had is refused with `taken`, and the message names a free one; anything but 2 or 3 letters with `bad_key`. A new `name` also renames the product's repository on GitHub, a little later, if it still has the name mandalia gave it (it keeps that when the new one is taken). `github` switches the copy on GitHub on or off (private, unless the whole product was published with `publish_package`); either way an open question about it is over. `publish_package` is the yes to publishing a library's package, or with `false` stops it. With the yes, `package_only: true` publishes only the package, in a public repository of its own named after it, and the product's repository stays private; left out, the whole product becomes public. A yes for the other way than before is carried out for the newest published version at once: it is put in the new place too and stays in the old one. A library's `libraries.package` says `publish`, `only`, `open` (the product's own repository was made public), `url` (where the releases are: the place of the chosen way once a version is there, until then where the published ones are), `newest`, `published`, `note` and `found`: what the search found in the history or the packed file, one `{ kind, file, ids }` for each kind in a file (`file` null for the notes on changes), never a value. `package_fine` is a list of those `ids` the person says are fine: they are remembered with what was allowed for the copy on GitHub, only ids that are listed count, and publishing is tried again at once. A `Product` has `github` (on or off), `github_url` (null until there is a repository), `github_sent_at` and `github_note` (what stopped it, in plain words). Switching off deletes nothing on GitHub |
| `DELETE /products/{key}` | | `{ used_by }`. The person's folder is kept |
| `POST /products/{key}/sources` | `{ host, purpose }` | `Product`. Adds an outside site to `sources`, or gives one that is there new words. The host is trimmed and taken in small letters; a name that is not a public site's, or an empty purpose, is refused with `bad_source`. The internet switch stays as it is |
| `DELETE /products/{key}/sources/{host}` | | `Product`. The site is closed for running steps too. A saved key that no other source asks for is removed |
| `POST /products/{key}/keys/{name}` | `{ value }` | `{}`. Saves or replaces the key that a source of the product asks for under `name` (another name is `not_found`). Spaces around it are taken off; a line break, nothing or more than 4000 bytes is refused with `bad_secret`. The answer comes once it is saved. A running product is started anew after that, also when the connection is closed, and its `run_state` says how that went; one that is starting then, within seconds of running. No answer of the API ever holds a key |
| `DELETE /products/{key}/keys/{name}` | | `{}`. Removes it. A running product is started anew after the answer, as for saving |
| `GET /products/{key}/icon` | | The product's picture, as bytes: the one its built `index.html` names, else mandalia's drawing from its name |
| `POST /products/{key}/start` | | `{}`. Also starts the products it uses, and starts this one even when one of those does not |
| `POST /products/{key}/stop` | | `{ used_by }`: the names of the products that use this one |
| `POST /products/{key}/hunt` | | `{}`. Starts a performance hunt. In each round a step measures the product and files what it measured to be slow as tickets in To do, labelled `10WH`; once those are closed (or wait for the person) the next round starts by itself. It ends after two rounds in a row without a merged win of medium or high, after 5 rounds, or when stopped. Refused with `no_version` before a version is finished, and with `busy` while a hunt is going on. It uses much of the Claude plan and no hunt starts by itself |
| `DELETE /products/{key}/hunt` | | `{}`. No new round starts; tickets under way finish. Refused with `not_hunting` when no hunt is going on |
| `POST /products/{key}/publish` | nothing, or `{ new_page? }` | `{}`. With `new_page`, for a published artifact only, it asks whether to publish it as a new page (a question of kind `publish_new`) and publishes nothing before the yes. For a product that is already published it publishes at once, and is refused with `busy` while something is being published |
| `POST /products/{key}/plans` | `{ request }` | `{ id }` |
| `POST /products/{key}/components` | `{ name }` | `{ id }`. A component is an area; a name that is there gives that area's id |
| `PATCH /components/{id}` | `AreaEdit`: `{ name?, description? }` | `{}`. `name` has 1 to 60 characters and no other area of the product may have it (`taken`), `description` (what belongs to it) at most 160. An emptied description of an area with tickets is written by mandalia again |
| `DELETE /components/{id}?move_to` | | `{}`. Removes the area. All its tickets, finished ones too, go to `move_to`, another area of the same product; while it has any, leaving that out is refused with `has_tickets`. Joining one area into another is this call |
| `POST /products/{key}/milestones` | `NewMilestone`: `{ name, description?, starts_on?, due_on? }` | `{ id }`. It comes last in the order |
| `POST /products/{key}/milestones/order` | `{ ids }`: the milestones in their new order | `{}` |
| `POST /products/{key}/releases` | `{ name, description? }`, `name` a number such as `0.2.0` | `{ id }` |
| `PATCH /releases/{id}` | `{ name?, description? }`. A finished version keeps its number | `{}` |
| `DELETE /releases/{id}` | refused while it has tickets | `{}` |
| `POST /products/{key}/releases/done` | `{ version, tickets: string[] }`: a version of mandalia itself went out with these finished tickets; what else was in it moves on | `{}` |

Each product in `GET /state` has `version` (its newest finished one, or null) and `later` (changes in use since).
| `PATCH /milestones/{id}` | `MilestoneEdit`: any of `{ name, description, starts_on, due_on, finished, open_to, tried }` | `{}`. A day given as null is cleared. `finished: true` finishes it, `false` opens it again. `tried: true` takes it off `to_try`. With open tickets, finishing needs `open_to` (another milestone's id, or null for none), else `has_open_tickets` |
| `DELETE /milestones/{id}?open_to` | | `{}`. With open tickets `open_to` is another milestone's id or `none`, else `has_open_tickets`. Its finished tickets are left in none |
| `PATCH /schedules/{id}` | `{ enabled }` | `{}`. `true` also starts a check again that stopped filing |
| `GET /plans/{id}` | | `{ plan: PlanRow, items: InterviewItem[], screens: string[], attempts: Attempt[] }` |
| `GET /plans/{id}/screens/{screen}` | | HTML with a policy that blocks scripts and the network. Show in `<iframe sandbox="">` |
| `POST /plans/{id}/answers` | `{ item, answer }` | `{}`. When every question of the round is answered, planning continues by itself |
| `POST /plans/{id}/changes` | `{ note }` | `{}` |
| `POST /plans/{id}/approve` | | `Product` (its key changes from the working one). The plan's `sources` are added to the product's, and then the internet is switched on |
| `POST /plans/{id}/retry` `/cancel` | | `{}` |
| `GET /tickets?product&status&type&priority&assignee&label&milestone&release&area&q` | | `Ticket[]`. `status`, `type`, `priority` take comma lists |
| `POST /tickets` | `NewTicket` | `Ticket`. Fields left out are filled in within a minute or so; `Ticket.lacks` names those still empty. `status: "backlog"` sets it aside (`parked`); without a status mandalia sorts it and starts it itself |
| `GET /tickets/{ticket}` | | `{ ticket: Ticket, links: Link[], comments: Comment[], attachments: Attachment[], attempts: Attempt[], events: Event[], children: Ticket[], question: Question \| null, measured: Measured \| null }` (`measured`: what the builder of a performance hunt's ticket measured) |
| `PATCH /tickets/{ticket}` | `Edit` | `Ticket` |
| `POST /tickets/{ticket}/move` | `{ status, resolution?, before? }` (`before`: ticket key to sit above) | `Ticket` |
| `POST /tickets/{ticket}/product` | `{ product }` (its key). The ticket gets a number there, the old one goes on leading to it. Refused (`cannot_move`) while it is worked on, and for groups, updates and undos | `Ticket` |
| `POST /tickets/bulk` | `{ tickets: string[], edit?: Edit, move?: Status }` | `{ failed: { ticket, message }[] }` |
| `POST /tickets/{ticket}/links` | `{ to, kind }` | `{}` |
| `DELETE /tickets/{ticket}/links` | `{ to, kind }` | `{}` |
| `POST /tickets/{ticket}/comments` | `{ body }`, or a form (below) | `{}` |
| `POST /tickets/{ticket}/answer` | a form (below), or `{ words }` | `{}`. For a ticket in `needs_you` that has no question: it goes back to work and its tries start over. Else `not_waiting` |
| `POST /tickets/{ticket}/attachments` | a form with `file`, any number up to 10 | `{}` |
| `GET /attachments/{id}` | | the file: PNG, JPEG, GIF and WebP to show, everything else (SVG and HTML too) as a download. `attachments` of a ticket holds the person's files (`added_by: "person"`, with `comment_id` when they came with a comment or an answer) and the pictures of its newest accepted review (`added_by: "review"`, with the review's `attempt_id` and the `criterion` each shows) |
| `POST /tickets/{ticket}/undo` | | `Ticket` |
| `POST /questions/{id}/answer` | `{ option }` (position from 0), or a form (below) with `option`, `words`, `file` | `{}`. A question about a ticket (`ticket_id`) also takes words and files, with a choice or alone; they never count as a choice, so nothing is published, sent, dropped or allowed by them. A question without a ticket refuses them (`choose`). All is saved together or not at all. A question of kind `github` is about something that looks like a key in a product's files: 0 switches its copy off, 1 sends it and remembers these findings. A yes to publishing (`publish` or `publish_new`, option 0) is refused with `busy` while something is being published; the question stays open. A question with `ask.adds` (`{ option, host, purpose }`, from a builder) lets the product reach `host`: choosing that option adds it, switches the internet on and resumes the ticket, all at once. Show the person `host` itself, not only the option's words |
| `GET /attempts/{id}/log` | | plain text, last 200 KB |
| `GET /reports?product&milestone&days&zone` | | `Report`: every figure of the reports page, for the product (its key) or, without one, for all. `days` is the period (30), `zone` the person's IANA time zone, by which days begin (UTC when unknown). Tickets count one each, not by size; groups never; dropped ones, and undone ones with their undoing, count neither as work nor as finished |
| `GET, POST /views` | `{ name, query }` | `SavedView[]` |
| `DELETE /views/{id}` | | `{}` |
| `GET, POST /rules` | `{ id?, name, rule: Rule, enabled }` | `RuleRow[]` |
| `DELETE /rules/{id}` | | `{}` |
| `PATCH /settings` | any part of `Settings` | `Settings`. `hours` is set whole: `{ zone, tickets, hunts }`, each `{ when: "any" \| "chosen" \| "never", days }` with `days` seven lists of hours 0 to 23 from Monday. `zone` is an IANA name; empty counts as UTC. Changed hours count at once and end a "Work now" |
| `POST /pause` `/resume` | | `{}` |
| `POST /hours/{tickets\|hunts}/now` | | `{}`. "Work now": lifts those work hours until the next chosen hour begins, or until taken back when no hour is chosen |
| `DELETE /hours/{tickets\|hunts}/now` | | `{}`. Takes that back |
| `POST /claude/terms` | | `{}`. The person accepted Anthropic's terms |
| `POST /claude/sign-in` | | `{}`. Starts Claude's own sign-in |
| `GET /claude/sign-in` | | `{ state: "idle" \| "starting" \| "waiting_for_code" \| "checking" \| "done" \| "failed", link, message }` |
| `POST /claude/sign-in/code` | `{ code }` | `{}`. Passed to Claude Code, never kept |
| `GET /github` | | `{ state: "idle" \| "starting" \| "waiting" \| "choose_place" \| "connected" \| "failed", link, code, account, places, place, message }`. `link` (only ever `https://github.com/login/device`) and `code` are there while `waiting`. `places` is where new repositories can go, the person's own account first, then their organizations. `message` says why it `failed` (signed out, too), that GitHub cannot be reached while `connected`, or, after disconnecting, what else the person can do |
| `POST /github/connect` | | `{}`. Starts GitHub's own sign-in |
| `POST /github/place` | `{ place }` | `{}`. One of `places`; refused with `no_place` otherwise. It counts for new repositories only |
| `DELETE /github` | | `{}`. Removes the sign-in, or stops one that is under way (then without a `message`). GitHub's repositories are left alone |
| `GET /phone` | | `{ state: "off" \| "starting" \| "sign_in" \| "approve" \| "https" \| "connected" \| "signed_out" \| "unreachable" \| "failed", link, address }`. `link` is only ever a page under `https://login.tailscale.com/`: the sign-in, approving this computer, or switching HTTPS on. `address` (`https://<machine>.<tailnet>.ts.net`) is there while `connected`. A change is announced with the topic `state` |
| `POST /phone/connect` | | `{}`. Switches it on, or asks Tailscale for a new sign-in |
| `DELETE /phone` | | `{}`. Signs out, removes the container and its volume and forgets the address; also cancels. Refused with `still_there` when Docker did not remove them |
| `POST /backup` | | `{ file }` |
| `GET /backups` | | `{ file, size, at }[]` |
| `DELETE /publishing` | | `{}`. Puts away the line about a finished or failed publishing |
| `GET /update` | | `{ current, latest, notes, trouble }`, asks the release address only when called. `latest` is never older than `current`. It is null when updating is off (no address, or no key in the build), and also when looking did not work, which `trouble` then says; neither is an error |
| `POST /update` | | `{}`. Installs the newest version and goes on by itself; see `updating` in `State`. Refused with `off`, `busy`, `no_release`, `nothing_newer`, `not_installed` or `no_space` |
| `DELETE /update` | | `{}`. Puts away the line about a finished or failed update |

A running product is at `http://<slug>.localhost:7700` (`address` above, when asked from this computer). It opens only for a browser the person let in to mandalia; other programs cannot open it. Each product's address has its own pass, the cookie `mandalia_entry_<port>` (`HttpOnly`, `SameSite=Lax`, that host only), which mandalia takes out of the `Cookie` header before passing a request on. The product's own cookies, its `Authorization` header and two-way connections go through unchanged.

- A page visit (a `GET` navigation) without the pass is sent (`303`) to `http://localhost:7700/pass?to=<slug>&at=<path and query>`. With a session that sends it back to `/_mandalia/pass` on the product's address with a code that works once, for 60 seconds and for that product, and so to the page asked for. Without a session it says to open mandalia from its shortcut; coming from another site, where the browser holds the session cookie back, it first shows one button.
- Any other request without the pass is `401` and never reaches the product.
- mandalia answers `/_mandalia/pass` itself and never passes it on.

The address at the phone needs no pass. An address with a short name it had before redirects there with the same path, and no other product is ever given that name. `uses` and `libraries` in `mandalia.json` take any of them, and a using product is told the address under the variable of each.

A page of one product links to another with `/_mandalia/open/<short name>`. mandalia answers that on every product's address and never passes it on: `303` to the other product's address of the same kind (localhost or phone), also from a short name it had before; `404` for no product's.

## The phone address

Switched on in Settings (`/phone/connect`), the engine knows one: a host such as `<machine>.<tailnet>.ts.net`, the Tailscale login it belongs to and the address of the Tailscale container (`Engine::set_phone`; none while it is off, and then nothing here applies). Tailscale serves it over https and passes the Host on. mandalia is at port 443, each product at 10000 + its `id`, so a rename never moves it.

- A request for that host counts only from the container's address with that login in `Tailscale-User-Login`; else `403`, and so is every other Host from that address. Never make it reachable with Tailscale Funnel.
- At 443 the login is the person: no cookie is set or accepted. A call that is not a GET needs `Origin: https://<host>`.
- To a product the request goes with Host `<slug>.localhost:7700` and, from the product's own page, that as its Origin, without any `Tailscale-*` header. Anything but a GET (also a two-way connection) from another Origin or none is `403`. A `Location` naming the localhost address comes back as the phone one.
- `address` of `GET /products/{key}` and every redirect to a product then name its https address.

## Words and files

A form is `multipart/form-data` with `words` (or `body`), `option`, and up to 10 parts with a file name, 20 MB each (`too_many`, `too_big`). A comment or answer with its files is a `Comment`; an answer to a question has `asked` (the question) and `chose` (the choice, or null).

## Milestones

`milestones` of `GET /products/{key}` is in the person's order; each `MilestoneRow` has `state` (`not_started`, `going_on` from its first day or first work, `finished`), `finished_at`, the tickets `done`, `open` and among those `building`, the same in points (`points_done`, `points_building`, `points_waiting`; no size counts as 1) and `ready_on`: an estimate from the points finished in the last 14 days, after what is left in the milestones before it, or null. Epics and dropped tickets are not counted.

A milestone is finished when its last ticket is closed (at least one of them as done) or by the person, and is opened again when an open ticket is added to it or one in it is reopened. Put tickets in or take them out with `milestone_id` of `PATCH /tickets/{ticket}` or `POST /tickets/bulk`; one the person takes out (`null`) stays out, and is not named in `lacks`.

## One product using another

`mandalia.json` may name other products by their short names (slugs): `"uses": ["nashor"]`. Only an `app` may. An unknown name, the product itself and a circle, also through several products, fail the check (`bad_uses` when a folder is taken in).

While both run, the using app and its timed jobs have an address in `NASHOR_URL` (the short name in capitals, `-` as `_`), such as `http://engine:20007`. Ask it from the server, not from the pages. Paths and query are passed on as they are, what comes back goes on piece by piece (server-sent events work), and the used product sees itself asked as `nashor.localhost:7700`. It stays good after either product or mandalia is updated; a stream that is open then breaks, so connect again.

When the request cannot be passed on, the answer is `{ code, message, fix }`: `503` with `used_stopped`, `used_broken`, `used_starting`, `used_not_built` or `used_gone`, `502` with `used_silent`, `403` with `not_used`.

While the using product is built, reviewed and checked, the released version of each used one runs beside that step with an empty data folder, under the same variable. So it does for a ticket that adds the name itself, once its branch holds it.

A build, review, diagnosis, plan or sorting is told of the other products: those under `uses`, and those the ticket (or the request, or the waiting tickets) names by short name, address variable or full name as whole words. A round of a performance hunt is told of those under `uses`. The `docs` folder of each one's released version lies in `/in/uses/<slug>/`, read-only: plain files only, at most 1 MB a file and 5 MB in all.

A product cannot open another at `http://<slug>.localhost`: that is for the person's browser, and asks for its pass.

## Checks that file tickets

An entry under `schedules` in a product's `mandalia.json` may have `files_ticket`: `{ title, body, criteria, limit }`, all four needed. `criteria` are a ticket's (`{ kind, text, run? }`), `limit` is 1 to 200.

The job of such an entry gets `WANTED_FILE` (`/wanted/items.json`), in a folder apart from `DATA_DIR` that is empty at each start. It writes a JSON list of names there. An empty list or no file means nothing is needed; a job that fails files nothing. A name has at most 80 characters: letters, digits, spaces and `- _ . :`. Others are left out and counted. A file that is no list, or over 1 MB, is not read.

mandalia files one ticket with those words and at most `limit` names under "What the check found". Its `reporter` is `check`.

In `schedules` of `GET /products/{key}`, `checks` says that an entry files tickets. Then `last_run_at` is when it last looked, `found` and `dropped` what it read, `ticket` the last one it filed, `note` why none was filed, and `stopped` is `unchanged` or `dropped` once it files no more.
