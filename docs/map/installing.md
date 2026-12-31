# Installing and updating

- What: `install/install.sh` (Mac), `install/install.ps1` (Windows) with `install/compose.yaml`; the button in Settings runs `crates/engine/src/update.rs`. `tests/up.sh` starts a test instance.
- Get there: run the installer; later, Settings.
- Try: no page to walk with Playwright. The installer tests in `crates/engine/src/installing.rs` use a stand-in for Docker; `tests/scenarios.mjs` "a new version is installed" needs real Docker.
- Goes wrong: the two networks `NAME-core` and `NAME-out` are not made by Compose. The installers run `mandalia networks` before Compose starts; anything else that starts `compose.yaml` has to do the same. Running an installer again makes missing ones.
- A release by itself (`release/auto.mjs`) that fails files "Fix the failed release" (an open one titled "A release could not be made" counts too) in mandalia's own product, whatever its key is: each earlier `FAIL` line with the lines after it, then the output's end. Its tests are in `installing.rs` too.
- A step of `release/auto.mjs` that passes its time limit is ended with everything it started, by `release/within.mjs` (its process group; on Windows `taskkill /T /F` on the ids found under it). The log, and the report of a failed build or installation, name the step. A copy folder that cannot be removed is said in plain words after the first failure, and the next run exits with 2 until it can be removed.
