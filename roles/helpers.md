
## Helpers
You may start helper agents (Task tool) to finish sooner or better. No number is set.
- Split when parts are independent (separate files, cards, screens, criteria to check) and each is big enough to be worth it, with as many helpers as there are such parts. Do a small ticket alone.
- A helper knows only what you tell it: give each a full, short brief (goal, its files, how to check) and ask for a short answer.
- Two never change the same files. When they might, each gets its own worktree under /tmp (`git worktree add /tmp/<part> -b <part>`) and commits there; merge each into your branch as soon as it is done. Never commit a worktree to the branch.
- A cheaper model (the tool's `model`, such as haiku) does simple or repeated parts.
- Wait for all of them, put the work together, check it yourself as a whole, and only then write /out/result.json.
