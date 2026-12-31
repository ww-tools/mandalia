# Settings: GitHub

`web/src/pages/settings/GitHubSettings.tsx`, at `/settings/github`; also reached by "Connect GitHub" under On GitHub on a product's How it runs. The engine's side is `crates/engine/src/github.rs`; what is sent once connected is in [github-copies.md](github-copies.md).

To try: the mock server starts connected, with nothing to choose. `POST /test/github` sets any state: `{"state":"idle"}`, `"starting"`, `"waiting"` (with `link`, `code`), `"choose_place"` or `"connected"` (with `account`, `places`, `place`), `"failed"` (with `message`). `npx playwright test github.spec` in `web/` after `npm run build`.

## Connect an account with a code
- There: "Connect GitHub", then a code with "Copy the code", "Open GitHub" and "Cancel". The page goes on by itself when GitHub has said yes.
- Get there: Settings, GitHub, while not connected.
- Try: from `idle`, press "Connect GitHub": `ABCD-1234` shows. Then set `connected` with `"account":"wren","places":["wren"],"place":"wren"`: "Connected to GitHub as wren."
- Goes wrong: "Cancel" goes back to "Connect GitHub" with no message. While the code is still being asked for (`starting`) there is no button. A reload keeps the code, but the time beside "Waiting for you at GitHub" starts again. A sign-in that did not work says why, with "Connect again".

## Choose where new repositories go
- There: asked once after signing in when the account has organizations ("Put them there"); afterwards the same choice under New repositories, saved as soon as it is picked.
- Get there: Settings, GitHub: the question right after signing in (`choose_place`), or under New repositories while connected, when the account has more than one place.
- Try: set `choose_place` with `"account":"wren","places":["wren","paper-club"]`, pick paper-club, press "Put them there". On the connected page pick wren.
- Goes wrong: with one place there is no choice at all. Before "Put them there" a pick is not saved, and a reload loses it. A change counts for new repositories only.

## Be signed out
- There: "GitHub signed you out. Connect again to go on." and one button, "Connect again". Home says nothing of it. A product that keeps a copy there says on its How it runs, under On GitHub, "GitHub is not connected, so nothing is sent there.", with "Connect GitHub" leading here.
- Get there: Settings, GitHub, after GitHub has ended the sign-in (`failed`).
- Try: set `failed` with that sentence as `message`, open `/products/PDF/how-it-runs` and press "Connect GitHub" under On GitHub; here "Connect again" shows a code.
- Goes wrong: the reason ("GitHub signed you out…") is on this page only. How it runs says just that GitHub is not connected.

## Disconnect
- There: "Disconnect", done at once without a question. The repositories on GitHub stay; the page says so and links to GitHub's list of programs, where "GitHub CLI" can be removed too.
- Get there: Settings, GitHub, while connected: "Disconnect" is under Account.
- Try: from `connected`, press "Disconnect": "Your repositories on GitHub stay as they are." and "Connect GitHub" show.
- Goes wrong: if the sign-in cannot be removed, the page says to try again ("Connect again" is its button).
