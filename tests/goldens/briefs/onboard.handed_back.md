# Set up app

This project was just added. It is at /workspace, read-only. Propose how to build and check it. The factory runs every command you propose once and shows the person the results.

## Return
Write /out/result.json:
{ "image", "setup": [...], "checks": [ { "id", "stage", "kind", "run", "what" } ], "notes" }
- `image`: a public container image with the project's toolchain, with a version tag.
- `setup`: commands that install dependencies. They run with network; checks run without.
- `checks`: what the project already uses, from its own build files and CI. `stage` is `fast` for seconds (types, lint) or `full` for the test suite. `kind` is `tests`, `lint`, `types` or `other`. `what` says in a few plain words what the check proves.
- `notes`: one or two plain sentences on what you did not find, for example no tests.

Propose only commands the project's own files support. Do not add a tool the project does not use.

## Handed back
The last result was refused. Fix exactly this:
- `plain_summary` holds code

## Project notes
Prices are in cents.
