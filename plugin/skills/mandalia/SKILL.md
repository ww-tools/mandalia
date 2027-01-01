---
name: mandalia
description: Work with mandalia, the app on this computer that builds products from tickets. Use when the person wants something built, changed or fixed in one of their mandalia products, asks how a product or ticket is coming along, mentions a ticket such as PDF-12, or says "add a ticket" or "make me an app".
---

Everything goes through the command `mandalia`. Run `mandalia help` for all of it, and add `--json` when you need details.

- Start with `mandalia status` and `mandalia product list` to find the right product key.
- Something new to make: `mandalia product new "<the idea in the person's words>"`, then tell them its questions are waiting in the browser (`mandalia open`).
- A larger change: `mandalia product change KEY "<what should be different>"`. mandalia plans it and asks them to approve.
- Making a product faster: `mandalia product hunt KEY` starts a performance hunt (stop it with `--stop`), which in rounds measures the product and files tickets labelled 10WH for what is slow. Run it only when the person asks for it, and tell them first that it uses a lot of their Claude plan.
- One small change or fix: `mandalia ticket add --product KEY --title "..." --body "..." --type bug|story|task`. It is built as soon as it can be; add `--later` only when the person wants it set aside. Look with `mandalia ticket list --product KEY --search "..."` first, so that nothing is added twice. The title starts with a verb and names the change and the part ("Fix the ticket's Due field saving incomplete dates"), with the product's own names and ordinary technical words: no synonyms or slogans.
- Every ticket has a size, milestone, release, area and due date. Leave them out and mandalia fills them in within a minute or so. Set one only when the person says what it should be (`--size`, `--milestone`, `--release`, `--area`, `--due` on `ticket add` or `ticket edit`, by name): what is set this way mandalia never changes. `mandalia ticket list --missing` shows what is still empty.
- The work hours say when mandalia builds tickets and when it works on performance hunts; the person sets them under Settings, Work hours. In the hours for performance hunts mandalia also starts hunts by itself; which products it may hunt is chosen there. `mandalia hours` shows them and what waits. A ticket that does not start may be waiting for its hours: say so, and leave the hours and "Work now" to them.
- Questions waiting for them: `mandalia questions`. Show the choices and let the person decide; then `mandalia answer <id> <number>`. Never answer for them.
- A change to mandalia itself is a ticket too, when `mandalia product list` shows it as a product.

Products share mandalia's design, so a change to how one looks goes through a ticket like any other. Some products build in a library, a product whose parts others use. "Change the buttons everywhere" is a ticket for the library (`--product` its key), not one for each product: they take the new version by themselves.

Do not edit files in a product's folder yourself. mandalia builds, checks and reviews each ticket. If the command says that mandalia is not running, ask the person to open it from its shortcut.
