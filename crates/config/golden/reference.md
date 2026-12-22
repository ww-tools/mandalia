# Configuration reference

Generated from the definitions of every key. Do not edit it by hand.

Keys marked place differ from machine to machine and are not part of the settings fingerprint. A block such as `[[forge]]` is written once for each item; its keys are listed with the block's name in front.

## General

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `schema` | The version of this file's layout. mandalia writes it; a file from a newer version is refused. | a whole number from 1 to 1 | 1 | advanced; place; file only: The layout version is written by mandalia itself. |
| `instance.name` | Shown in the dashboard, so you can tell this installation from another one. | text of 1 to 64 characters | `home` | simple; place |
| `instance.timezone` | Decides what time of day means in schedules and quiet hours, for example UTC or Europe/Amsterdam. | text of 1 to 64 characters | `UTC` | simple; place |
| `instance.port` | The port the interface answers on. It can be reached from this computer only. | a whole number from 1024 to 65535 | 7700 | advanced; place; needs restart |

## Folders

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `instance.data_dir` | Where mandalia keeps its database, files and secrets. | text of 1 to 1024 characters | `/data` | advanced; place; needs restart; file only: Moving the data folder means moving its files too, so it is changed by hand while mandalia is stopped. |
| `projects.home` | New projects are created here, one folder each. | text of 1 to 1024 characters | `/data/projects` | simple; place |
| `project.id` | A short name for the project, used in commands and addresses. | a short name (lowercase letters, digits, `-`, `_`) | none | simple; It must be stated. |
| `project.path` | The folder on this computer that holds the project. No agent ever works in it directly. | text of 1 to 1024 characters | none | simple; place; It must be stated. |

## AI provider

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `runtime_account.id` | A short name for this account, used by the efforts that run on it. | a short name (lowercase letters, digits, `-`, `_`) | none | simple; It must be stated. |
| `runtime_account.runtime` | How this account does its work. The practice kind is for trying things out and needs no key. | one of: claude-code, scripted | none | simple; It must be stated. |
| `runtime_account.provider` | Which AI provider this account uses, as named in the list setup shows. | text of 1 to 64 characters | none | simple |
| `runtime_account.auth` | How this account proves who it is, such as a key or a login. It must be stated for every account but the practice kind. | one of: api_key, subscription, cloud, app, token | none | simple; It must be stated, except on the scripted account. |
| `runtime_account.api_key` | A reference to where the key is stored. The key itself is never written here. | a reference: `secret:<name>`, `env:<NAME>` or `file:<path>` | none | simple |
| `runtime_account.parallel` | The most agent steps using this account at once. Left out, a subscription takes one. | a whole number from 1 to 16 | none | simple |

## Agents

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `policy.work_failures_escalate_at` | After this many failed tries on a job, the next try uses the next stronger effort. | a whole number from 1 to 50 | 2 | advanced |
| `policy.work_failures_diagnose_at` | After this many failed tries on a job, mandalia asks for a diagnosis of why it keeps failing. | a whole number from 1 to 50 | 3 | advanced |
| `policy.work_failures_park_at` | After this many failed tries on a job, it is set aside for you to look at. | a whole number from 1 to 50 | 6 | advanced |
| `telemetry.unopened_after` | A file that no agent opened in this many tries is listed; for mandalia itself, a request to look at it is made. | a whole number from 1 to 1000 | 20 | advanced |
| `profiles.account` | The AI account that does the work at this effort. | a short name (lowercase letters, digits, `-`, `_`) | `scripted` | simple |
| `profiles.model` | The model the account uses at this effort. | text of 1 to 128 characters | `scripted` | simple |
| `profiles.max_turns` | The most back-and-forth turns one step may take at this effort. | a whole number from 1 to 10000 | 300 | advanced |
| `profiles.timeout_minutes` | A step that runs longer than this at this effort is stopped. | minutes, from 1 to 1440 | 60 | advanced |

## Code host

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `forge.id` | A short name for this code host connection. | a short name (lowercase letters, digits, `-`, `_`) | none | simple; It must be stated. |
| `forge.kind` | The local one is always there; the others connect to a hosting service. | one of: local, github | none | simple; It must be stated. |
| `forge.token` | A reference to where the access key is stored. The key itself is never written here. | a reference: `secret:<name>`, `env:<NAME>` or `file:<path>` | none | simple |
| `forge.api_url` | Only for an enterprise host: the address of its programming interface. | text of 8 to 2048 characters | none | advanced |

## Spending

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `budget.reserve_for_human_percent` | New agent steps are held when this much of any usage window is left, so you can still work yourself. | a whole number from 0 to 100 | 20 | simple; careful: Lowering it lets agents use up your allowance, and you may have none left when you need it. |
| `budget.self_work_share_percent` | The most of the last seven days of agent spending that work on mandalia itself may take. | a whole number from 0 to 100 | 20 | advanced |
| `budget.weekly_floor` | What a normal week costs. The share for improving mandalia is taken of this or of what was really spent, whichever is more. | an amount of money from 0 to 1000000 | 100 | advanced |
| `budget.self_work_sprint_until` | Until this time, work on mandalia itself may take any share of the spending. Leave empty for no sprint. | a UTC time like 2027-01-10T00:00:00Z | none | advanced |
| `budget.ticket_cost_ceiling.small` | A small job that has cost this much is set aside for you to look at. | an amount of money from 0 to 1000000 | 3 | simple |
| `budget.ticket_cost_ceiling.standard` | A standard job that has cost this much is set aside for you to look at. | an amount of money from 0 to 1000000 | 10 | simple |
| `budget.ticket_cost_ceiling.large` | A large job that has cost this much is set aside for you to look at. | an amount of money from 0 to 1000000 | 25 | simple |

## Automation

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `policy.merge` | Whether a change that passed every check is published to the project by itself, or waits for you to approve it. | one of: auto, approval | `auto` | simple; careful: Changes that pass the checks reach your project without you looking at them first. |
| `upgrade.mode` | What to do with a release package you opened: install it, ask first, or leave it. Nothing is fetched unasked. | one of: auto, approval, off | `auto` | simple |
| `upgrade.canary_minutes` | How long a new version runs on trial before the old one is let go. | minutes, from 1 to 1440 | 15 | advanced |
| `upgrade.require_approval_for` | Kinds of upgrade that wait for your approval even when upgrades are automatic. | a list of up to 2 of: schema, module_api | schema, module_api | advanced; careful: A kind of upgrade you take out of the list will install without asking you. |
| `questions.default_after_hours` | A question whose answer can be changed later takes the recommended choice after this long. 0 means it always waits for you. | a whole number from 0 to 9600 | 24 | simple |

## Workers

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `instance.runner_listen` | Where this computer listens for workers on your other computers. Leave empty to work on this computer only. | text of 3 to 255 characters | none | advanced; place; needs restart; careful: Other computers on your network will be able to reach this address. |
| `instance.runner_url` | What workers on other computers use to reach this installation. | text of 3 to 2048 characters | none | advanced; place; needs restart |
| `limits.max_parallel` | The most agent steps running at the same moment, across all projects. | a whole number from 1 to 64 | 4 | simple |
| `limits.per_project` | The most agent steps running at once in a single project. | a whole number from 1 to 64 | 2 | advanced |
| `limits.tick_seconds` | How often mandalia looks for work to hand out and things that went wrong. | a whole number from 1 to 3600 | 5 | advanced; needs restart |
| `runner.builtin.enabled` | Whether work runs on this computer's own worker. Turn it off only if other computers do all the work. | true or false | true | advanced; needs restart |
| `runner.builtin.labels` | What the built-in worker can do. A step runs only on a worker that has every label it asks for. | a list of up to 20 short words | linux, docker | advanced |
| `runner.builtin.capacity` | How much work the built-in worker takes at once, in weight units. A heavy step weighs more. | a whole number from 1 to 1000 | 8 | simple |
| `runner.builtin.engine_socket` | How the built-in worker reaches the container engine on this computer. | text of 1 to 1024 characters | `/var/run/docker.sock` | advanced; place; needs restart |
| `runner.builtin.step_image` | The id of the container image that steps run in. The program that starts mandalia sets it. | text of 1 to 128 characters | none | advanced; place; needs restart |
| `runner.builtin.data_volume` | The name of the container volume that holds the data folder. Leave empty when the data folder is an ordinary folder. | text of 1 to 255 characters | none | advanced; place; needs restart |
| `runner.builtin.scripts` | What the practice account plays, one file for each script. Leave empty and every practice step goes well. | text of 1 to 1024 characters | none | advanced; place; needs restart |
| `timeouts.agent_silence_seconds` | An agent that shows nothing new for this long is stopped and tried again. | a whole number from 10 to 86400 | 600 | advanced |
| `timeouts.command_silence_seconds` | A check or command that shows nothing new for this long is stopped and tried again. | a whole number from 10 to 86400 | 600 | advanced |
| `timeouts.workspace_grace_seconds` | How long the folder of a finished job stays before it is cleared. Unpublished work is saved first. | a whole number from 1 to 604800 | 3600 | advanced |

## Modules

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `modules.enabled` | The modules of this release that are on. Empty means mandalia on its own. | a list of up to 50 short words | empty | simple; needs restart |

## Backups

| Key | What it does | Accepts | Default | Notes |
|---|---|---|---|---|
| `backup.every_hours` | How often mandalia makes a backup of its data. | a whole number from 1 to 720 | 6 | simple |
| `backup.keep` | How many backups are kept; older ones are removed. | a whole number from 1 to 1000 | 14 | advanced |
| `backup.verify_restore` | How often a backup is restored into a scratch folder to prove it can be used. | one of: weekly, monthly, never | `weekly` | advanced |
| `retention.spend_days` | How long the record of what each agent step cost is kept; at least a week, because the weekly share needs it. | a whole number from 7 to 3650 | 90 | advanced |
| `retention.verdicts_days` | How long the reviewers' verdicts on finished changes are kept. | a whole number from 1 to 3650 | 30 | advanced |
| `retention.gate_results_days` | How long the results of the automatic checks are kept. | a whole number from 1 to 3650 | 30 | advanced |
| `retention.eval_cases_days` | How long the cases kept to test the agents are kept. | a whole number from 1 to 3650 | 365 | advanced |
