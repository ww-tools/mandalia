# mandalia

Version 0.3.0: the mandalia application's first window, with setup inside it.
New in 0.3: you choose where the application goes, where new projects go, and
which folders on this computer already hold projects.
The mandalia kernel (the factory itself) is not built yet, so this version
prepares a machine for it and starts nothing. The design it is heading for is
in the rebuild package, `spec/13-native-app.md`.

## Run it

Double-click `dist\mandalia-0.3.0-windows-x86_64.exe`. A window named mandalia
opens and shows setup.

**Windows may refuse to open the window.** The programs are not signed, and
with Smart App Control on, Windows decides build by build. On the build
machine it blocked the last 0.2 window; for 0.3 it allows the window and the
one file in `dist`, and blocks the command line (`mandalia-cli-…exe`, and so
the installed `mandalia.exe`). When the window is blocked, a console window
opens in its place, says so, and runs the same setup in your browser. The lasting fix
is a code-signing certificate. Do not turn a Windows protection off for this.

Setup does these things, and shows each one before doing it:

1. Asks about folders (changes nothing). Each has a suggestion, a field to type
   in and a Browse button:
   - **Install mandalia in.** Suggested: `%LOCALAPPDATA%\Programs`. The programs
     go in a folder named `mandalia` inside the folder you choose. Folders that
     Windows owns, network folders and folders that already hold something
     else are refused, with the reason.
   - **Put new projects in.** Suggested: `mandalia` in your user folder.
   - **Projects you already have.** Any folders. Setup notes where each one is
     and gives it a name from the folder's name. It changes nothing inside them.
2. Checks the computer (changes nothing).
3. Finds a running container engine, or offers to install Docker Desktop.
4. Copies the programs to the folder you chose (`mandalia-app.exe` is the
   window, `mandalia.exe` the command line) and adds that folder to your user
   PATH. The PATH as it was is saved beside them in `path-before-setup.txt`.
   Makes the projects folder if it is not there.
5. Creates the instance in `%LOCALAPPDATA%\mandalia\instances\home\`: `config.toml`
   (which names the projects folder and your projects) and an owner-only
   `secrets\` folder.
6. Tests each credential you enter with its provider and stores it only if the
   provider accepts it. A credential is optional.
7. Writes a report and a manifest of everything it changed.

Once mandalia is installed, the application folder is fixed. To move it,
uninstall, then run setup again and choose the new folder; your instance and
its credentials are kept. The projects folder and the list of projects stay
editable on the Folders page when setup is run again; changing them after an
install has not been tried yet.

Opening the window and closing it without pressing anything changes nothing.
There is no shortcut yet: after setup, the window is `mandalia-app.exe` in the
folder you chose (`%LOCALAPPDATA%\Programs\mandalia\` unless you changed it).

For scripts there is a command line, `dist\mandalia-cli-0.3.0-windows-x86_64.exe`
(`mandalia` once setup has run):

| Command | What it does |
|---|---|
| `mandalia-cli-…exe setup --defaults --dry-run` | Lists what would change. Changes nothing. |
| `mandalia-cli-…exe setup --defaults` | Installs with default answers, no questions. |
| `mandalia-cli-…exe setup --answers FILE` | Installs from an answers file (below). |
| `mandalia-…exe --root DIR` | Rehearsal: everything is written inside `DIR`, and no dependency is installed. |
| `mandalia doctor` | Checks an install again. |
| `mandalia secret list` | Lists stored credentials by name and fingerprint. |
| `mandalia agents` | Lists the six agent roles and what each may touch. `--brief ROLE` prints one role's brief; `--json` prints the definitions. No role runs until the kernel exists. |
| `mandalia uninstall` | Removes what setup installed. Keeps the instance. Keeps the projects folder unless it is empty, and never touches a project folder you added. |
| `mandalia uninstall --delete-data home` | Also deletes the instance and its credentials. |

Exit codes: 0 done, 1 a check failed, 2 the program could not run, 3 a restart
is needed (setup continues by itself after you sign in).

### Answers file

```toml
[folders]
install = 'D:\Apps'                    # empty or left out: the suggested folder
projects = 'D:\Projects'               # empty or left out: the suggested folder
repositories = ['D:\Sites\My Site']    # projects already on this computer

[instance]
name = "home"
listen = "127.0.0.1:7700"

[dependencies]
install_missing = true
accept_terms = true          # you accept Docker's licence; setup never does it for you

[[runtime_account]]
id = "main"
runtime = "claude-code"
provider = "anthropic-api"
auth = "api_key"
api_key = "env:ANTHROPIC_API_KEY"   # a reference: env:NAME, file:PATH or secret:NAME

[[forge]]
id = "gh"
kind = "github"
auth = "token"
token = "env:GH_TOKEN"
```

A credential value written directly into this file is refused.

## What this version does not do

- **No kernel.** Nothing is started, and the smoke run is reported as "not
  available", never as passed.
- **Windows only.** The window program also compiles, lints and passes its
  tests for Linux, but it has never been run there and has no package.
  Nothing has been built for macOS: that needs a Mac.
- **Not the finished application.** No shortcut, no entry among installed
  programs, no tray icon, no "one instance" rule. Closing the window ends the
  program once a running step has finished.
- **Nothing is signed.** See "Run it" for what Windows does about that.
- **Folders, on Windows:** the Folders page was driven in the real window in a
  test folder, through to a finished install in the chosen folder. Not run on
  Windows, because the 0.3 command line is blocked there: the `[folders]`
  answers, `doctor` and `uninstall` with chosen folders. The test suite covers
  them on Linux. Never tried: a second drive, a folder Windows owns outside a
  test folder, and a cloud-synced folder.
- **No kernel uses the projects yet.** Setup records the projects folder and
  your project folders in `config.toml`; nothing reads them until the kernel
  exists.
- **Never run for real:** installing Docker Desktop, the administrator prompt,
  the publisher-signature check on a download, turning on WSL, and continuing
  after a restart. They could not be exercised on the build machine, which
  already has Docker Desktop. The plan they follow is unit-tested; the actions
  are not.
- **Signing in with a Claude subscription is not finished.** Setup can note the
  account; the sign-in itself happens in the running application, not here.
- **A good API key was never tried.** A made-up key is refused by both
  providers as expected; the accepted path is tested only against a stand-in.
- Not included: cloud routes (Amazon Bedrock, Google Cloud), a GitHub app, a
  terminal-prompt wizard, an in-page terminal for vendor sign-in, a proxy or a
  custom certificate authority, `doctor --fix`.

## Check

`./check` (`.\check.ps1` from PowerShell) is the single definition of green. It
needs Git and Docker. Both run the same stages, `build/stages.sh`, in the `sh`
that comes with Git.

| Run | Stages, those on one line beside each other |
|---|---|
| `./check --fast` (`-Fast`) | `rust-fetch`, `interface-fetch`<br>`rust` (format, structure, lint, tests), `interface-check` (type check, lint, tests, build) |
| `./check` | `rust-fetch`, `interface-fetch`, `browser-image`<br>`rust` (with the slow suites, the Windows lint and the advisories), `interface-check`<br>`audit`<br>`end-to-end`<br>`browser` |

The fetch stages need the network, so a fresh clone needs nothing done by hand.
Each stage's output is printed whole when it ends. After a line with a failure
nothing more is started, and the last line names the failed stages and those not
run. Ctrl-C stops what was started.

## Build

Needs Docker only.

```powershell
.\build.ps1
```

It lints (`clippy -D warnings`, for Linux and for Windows), runs the tests, and
cross-compiles the Windows programs. `dist\mandalia-0.3.0-windows-x86_64.exe` is
one file that carries the window, the command line and `WebView2Loader.dll`
(Microsoft's, which the window needs beside it); it unpacks them to a new
temporary folder, starts the window, and removes the folder when the window
closes.

To remove everything the build left in Docker:

```powershell
docker image rm mandalia-toolchain
```

```powershell
docker volume rm mandalia-build-target mandalia-build-cargo mandalia-advisory-db
docker volume rm mandalia-web-node-modules mandalia-web-npm-cache
```

Builders that ran their tests beside each other may also have left these build caches:

```powershell
docker volume rm mandalia-build-target-run mandalia-build-target-setup
```

## Layout

| Path | Holds |
|---|---|
| `crates/shell` | The window: `mandalia-app`. A native window (the `tao` and `wry` libraries) that shows the setup pages and nothing else. |
| `crates/onefile` | The one file to double-click. Outside the workspace; built last, from the other programs. |
| `crates/mandalia` | The command line. |
| `crates/agents` | The agent roles as data: `roles/` (what each may touch), `briefs/` (what each is told, with a byte budget), `examples/` (one valid result each), and `src` (the result types the kernel will parse, and the checker that refuses a persona, a vendor name, a second writer or a seventh role). The reasons are in the rebuild package, `spec/12-agents.md`. |
| `crates/setup/src` | Setup: `steps` (the ten steps), `folders` (the folder rules and the folder list), `deps` (dependency plan), `checks` (system check), `probe` (tests a credential), `secrets`, `manifest`, `uninstall`, `wizard` (the local page), `host` and `windows` (everything that touches the machine). |
| `crates/setup/data` | The dependency table. |
| `crates/providers` | What each adapter offers to sign in to, one file each in `data/`. Vendor facts live here, not in code. |
| `crates/setup/tests` | Whole-install tests in a test root. |
