# The command line

Made from the table of commands in `crates/cli/src/table.rs`. Do not edit it by hand:
run the tests of the `cli` crate with `MANDALIA_UPDATE_GOLDEN=1`.

```text
With any command:
  --data-root FOLDER   the data folder of the work engine
  --instance NAME      the installed instance to use (home unless said)
  --root FOLDER        a test root: everything is inside it and nothing is installed
  --json               print the answer as it came

It ends with 0 when done, 1 when a check failed or the answer was no, 2 when the command was
wrong or broke, and 3 when the computer must restart before setup can go on.
```

## serve

```text
mandalia serve
  Run the work engine for a data folder until it is told to stop.
  --migrate                    Bring older records up to date, after a backup.
  --web FOLDER                 Where the built interface is.
  --listen-all                 Answer on every address of this container; publish the port to this computer only.
  --session-secret-file FILE   The secret the app shows to be given a window.
  --stop-on-stdin-close        Stop when the program that started it goes away.
```

Not in the app: The app starts and stops it by itself.

## runner

```text
mandalia runner
  Run a worker that takes work from a running work engine.
  --kernel ADDRESS             Where the work engine listens for workers, as host and port.
  --token-file FILE            A file holding the key made with: mandalia tokens new
  --name NAME                  What tells this worker's containers apart.
```

Not in the app: A worker on another computer has no window.

## step play

```text
mandalia step play FILE
  Play a practice script; a worker starts this inside a step.
```

Not in the app: The workers' own step; no person uses it.

## relay

```text
mandalia relay
  Pass a step's secure connections to the listed names only; a worker starts this.
  --listen ADDRESS             Where to listen, as address and port.
  --from NETWORK               The only network whose callers are served, such as 172.20.0.0/16.
  --allow NAME                 A name that may be reached, as name or name:port (443). May be repeated.
  --allow-private              For tests: let a name point inside the local network.
```

Not in the app: The workers' own helper; no person uses it.

## stop

```text
mandalia stop
  Ask a running work engine to stop.
```

Not in the app: The app stops it when you quit.

## setup

```text
mandalia setup
  Set up mandalia, or with --data-root only a data folder.
  --defaults                   Every default answer, no questions.
  --answers FILE               Answers from a file, no questions.
  --dry-run                    Show what would change and change nothing.
  --no-browser                 Serve setup on a local address, with no window.
  --resume                     Go on after a restart of the computer.
```

In the app: `setup`.

## doctor

```text
mandalia doctor
  Check what setup installed on this computer.
  --fix                        Repair what can be repaired without changing your choices.
```

In the app: `advanced.system`.

## uninstall

```text
mandalia uninstall
  Remove what setup installed; your data is kept.
  --yes                        Do not ask first.
  --delete-data NAME           Also delete the instance with this name.
```

Not in the app: The computer's own list of programs removes it.

## secret list

```text
mandalia secret list
  List the keys an install holds, read from its files; never a value.
```

In the app: `settings.keys`.

## agents

```text
mandalia agents
  List the roles and what each may do.
  --brief ROLE                 Print one role's brief as it receives it.
```

In the app: `settings.agents`.

## config check

```text
mandalia config check [FILE]
  Check a settings file and name every problem.
```

In the app: `settings`.

## config show

```text
mandalia config show
  Show the settings file as it would be used, with no keys.
```

In the app: `settings`.

## replay

```text
mandalia replay INCIDENT|FROM..TO
  Play the recorded steps again and show where a problem was decided.
  --save FOLDER                Write the run as a scenario file into this folder.
```

Not in the app: A tool for whoever looks into a fault.

## status

```text
mandalia status
  What is going on.
```

In the app: `home`.

## watch

```text
mandalia watch
  Print what happens as it happens.
  --count N                    Stop after this many events.
```

In the app: `home`.

## projects list

```text
mandalia projects list
  The projects.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `projects`.

## projects show

```text
mandalia projects show ID
  One project.
```

In the app: `projects`.

## projects add

```text
mandalia projects add FOLDER|ADDRESS
  Add a project from a folder or an address.
  --name NAME                  What to call it.
```

In the app: `projects.add`.

## projects remove

```text
mandalia projects remove ID
  Stop using a project. Its folder is left alone.
```

In the app: `projects.stop`.

## projects folders

```text
mandalia projects folders
  The folders a project may be added from.
  --path FOLDER                Look inside this folder.
```

In the app: `projects`.

## projects manifest

```text
mandalia projects manifest ID
  How the project is checked.
```

In the app: `projects`.

## projects save-manifest

```text
mandalia projects save-manifest ID
  File a request that changes how the project is checked.
  --file FILE                  The new text.
```

In the app: `projects.settings.save`.

## projects onboard

```text
mandalia projects onboard ID
  Read a project and propose how to check it.
```

In the app: `projects.onboard.ask_again`.

## projects proposal

```text
mandalia projects proposal ID
  Show the proposal of how to check a project.
```

In the app: `projects`.

## projects accept

```text
mandalia projects accept ID
  File a request that saves the proposal.
```

In the app: `projects.onboard.accept`.

## drafts new

```text
mandalia drafts new PROJECT TEXT
  Have requests written up from what you want.
```

In the app: `home.add_request`.

## drafts show

```text
mandalia drafts show ID
  Show a draft as far as it is.
```

In the app: `home`.

## drafts change

```text
mandalia drafts change ID TEXT
  Say it again, or answer a question.
```

In the app: `home.draft.change`.

## drafts start

```text
mandalia drafts start ID
  File the requests of a ready draft.
```

In the app: `home.draft.start`.

## drafts drop

```text
mandalia drafts drop ID
  Throw a draft away.
```

In the app: `home.draft.cancel`.

## tickets list

```text
mandalia tickets list
  Requests and tasks.
  --project ID                 Only this project.
  --state STAGE                Only those at this stage.
  --needs-you                  Only those that wait for you.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `home`.

## tickets show

```text
mandalia tickets show ID
  One request with its history.
```

In the app: `request`.

## tickets new

```text
mandalia tickets new
  File a request.
  --project ID                 The project it is for.
  --title TEXT                 A short name for it.
  --body TEXT                  What is wanted.
  --effort SIZE                small, standard or large.
  --done-when TEXT             A sentence that must be true; may be repeated.
  --check COMMAND              A command that must succeed; may be repeated.
```

Not in the app: A request is made through a draft, which the person can read and change first.

## tickets diff

```text
mandalia tickets diff ID
  What a request changed.
```

In the app: `advanced.request`.

## tickets cancel

```text
mandalia tickets cancel ID
  Cancel a request.
```

In the app: `request.cancel`.

## tickets restart

```text
mandalia tickets restart ID
  Try a stuck request again.
  --change TEXT                What to do differently.
```

In the app: `request.restart`.

## tickets undo

```text
mandalia tickets undo ID
  File a request that takes a published change back.
```

In the app: `request.undo`.

## needs-you

```text
mandalia needs-you
  What waits for you, oldest first.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `needs_you`.

## answer

```text
mandalia answer ID CHOICE
  Answer a question, or skip a to-do.
```

In the app: `home.need.answer`.

## approve

```text
mandalia approve STEP
  Approve what waits at a step.
```

In the app: `home.need.approve`.

## reject

```text
mandalia reject STEP
  Ask for changes instead of approving.
  --note TEXT                  What should change.
```

In the app: `home.need.approve`.

## runs list

```text
mandalia runs list
  The runs, newest first.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `advanced.runs`.

## runs show

```text
mandalia runs show ID
  One run with its steps.
```

In the app: `advanced.runs`.

## runs artifacts

```text
mandalia runs artifacts ID
  The files a run produced.
```

In the app: `advanced.runs`.

## runs start

```text
mandalia runs start PROJECT PIPELINE
  Start a project's own steps.
```

Not in the app: Steps start by themselves or from a schedule.

## attempts show

```text
mandalia attempts show ID
  One attempt.
```

In the app: `advanced.request`.

## logs

```text
mandalia logs ATTEMPT
  The log of an attempt.
  --from BYTE                  Start at this place in the log.
```

In the app: `advanced.request`.

## blob

```text
mandalia blob HASH
  Write out a file that a step produced.
```

In the app: `advanced.runs`.

## activity

```text
mandalia activity
  What happened, newest first.
  --project ID                 Only this project.
  --ticket ID                  Only this request.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `home`.

## pause

```text
mandalia pause
  Stop new work from starting.
```

In the app: `app.pause`.

## resume

```text
mandalia resume
  Let work start again.
```

In the app: `app.resume`.

## services list

```text
mandalia services list
  The services.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `advanced.services`.

## services enable

```text
mandalia services enable ID
  Switch a service on.
```

In the app: `advanced.service.enable`.

## services disable

```text
mandalia services disable ID
  Switch a service off.
```

In the app: `advanced.service.disable`.

## schedules list

```text
mandalia schedules list
  The schedules.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `advanced.schedules`.

## schedules enable

```text
mandalia schedules enable ID
  Switch a schedule on.
```

In the app: `advanced.schedule.enable`.

## schedules disable

```text
mandalia schedules disable ID
  Switch a schedule off.
```

In the app: `advanced.schedule.disable`.

## schedules run

```text
mandalia schedules run ID
  Run a schedule now.
```

In the app: `advanced.schedule.run`.

## metrics

```text
mandalia metrics
  How the work is going, in numbers.
```

In the app: `advanced.budget`.

## incidents list

```text
mandalia incidents list
  The problems.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `advanced.system`.

## incidents show

```text
mandalia incidents show ID
  What happened before a problem.
```

In the app: `advanced.system`.

## incidents clear

```text
mandalia incidents clear ID
  Mark a problem as dealt with.
```

In the app: `advanced.incident.clear`.

## runners

```text
mandalia runners
  The workers.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `advanced.system`.

## tokens new

```text
mandalia tokens new
  Make a one-time code for another worker.
```

In the app: `settings.workers.add`.

## roles

```text
mandalia roles
  The roles with their accounts and models.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `settings.agents`.

## config explain

```text
mandalia config explain [KEY]
  What each setting means.
```

In the app: `settings`.

## config get

```text
mandalia config get [KEY]
  The settings in use.
```

In the app: `settings`.

## config set

```text
mandalia config set KEY VALUE ...
  Change settings.
```

In the app: `settings.save`.

## config history

```text
mandalia config history
  Earlier versions of the settings.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `settings.advanced`.

## config restore

```text
mandalia config restore VERSION
  Go back to an earlier version of the settings.
```

In the app: `settings.history.restore`.

## personal get

```text
mandalia personal get
  Your own choices of look and notices.
```

In the app: `settings.look`.

## personal set

```text
mandalia personal set KEY VALUE ...
  Change your own choices.
```

In the app: `settings.personal.change`.

## secrets list

```text
mandalia secrets list
  The keys by name; never a value.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `settings.keys`.

## secrets set

```text
mandalia secrets set NAME
  Store a key that is read from standard input.
```

In the app: `settings.secret.store`.

## secrets test

```text
mandalia secrets test NAME
  Try a stored key with its provider.
```

In the app: `settings.secret.test`.

## secrets remove

```text
mandalia secrets remove NAME
  Remove a stored key.
```

In the app: `settings.secret.remove`.

## setup state

```text
mandalia setup state
  How far setup has come.
```

In the app: `setup`.

## setup choices

```text
mandalia setup choices
  The ways to sign in that this version offers.
```

In the app: `setup`.

## setup step

```text
mandalia setup step STEP ACTION
  Do or skip one step of setup. A key or a sign-in code is read from standard input.
  --capacity N                 How much runs at once, for the workers step.
  --folder FOLDER              The folder of a project, for the project step.
  --option ID                  The way to connect, from setup choices.
  --account ID                 The AI account the action is about.
  --accept-terms               You read the terms and agree to them.
  --field NAME                 What the key read from standard input is called; api_key if left out.
```

In the app: `settings.account.add`.

## backups list

```text
mandalia backups list
  The backups.
  --after CURSOR               Go on from where the last page ended.
  --limit N                    Show at most this many.
```

In the app: `settings.backups`.

## backups make

```text
mandalia backups make
  Make a backup now and try it out.
```

In the app: `settings.backups.make`.

## backups restore

```text
mandalia backups restore ID
  Put a backup in place at the next start.
```

In the app: `settings.backups.restore`.

## checks

```text
mandalia checks
  Check the running installation.
```

In the app: `advanced.system`.

## checks repair

```text
mandalia checks repair ID
  Repair what a check found.
```

In the app: `advanced.doctor.repair`.

## heartbeat

```text
mandalia heartbeat
  When the regular check last ran, and how long each part took.
```

In the app: `advanced.system`.

## about

```text
mandalia about
  Version and licences.
```

In the app: `settings.about`.

## account sign-in

```text
mandalia account sign-in ID
  Sign an AI account in with the AI program's own sign-in.
  --accept-terms               You read the terms and agree to them.
```

Not in the app: The app gets its own page for this; here the program is typed into.

## account sign-out

```text
mandalia account sign-out ID
  Sign an AI account out and remove its sign-in from this computer.
```

Not in the app: The app gets its own page for this.

## parity

```text
mandalia parity
  Each command and action with the app control that does the same.
```

Not in the app: The check that every action has a control.

## version

```text
mandalia version
  The version of this program.
```

In the app: `settings.about`.

## help

```text
mandalia help [COMMAND]
  What a command does.
```

Not in the app: Help for the command line itself.
