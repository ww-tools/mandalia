// The parity seed (spec 11-app U1, "the generated table of U1"): every control of the application that changes something,
// with its id and the API call it makes. The Rust side builds the U1 parity table from this list, matching each
// `GET /parity` row's `control` to an id here. `controls.test.ts` checks the list against the calls the source makes:
//   - every endpoint that changes something is called by a control, or is in `NO_CONTROL` with the reason;
//   - every call written here is one the source makes;
//   - ids are unique and have the form `view.thing`.
// A control that only moves around the interface (opens a page, filters, selects) makes no call and is not listed:
// nothing about it can differ between the app and the command line.
import type { EndpointKey } from '../api/types.ts';

interface Control {
  /** `view.thing`, such as `home.add_request`. */
  id: string;
  /** What the person presses or does, in the words of the table. */
  does: string;
  /** The calls it makes, in order. */
  calls: readonly EndpointKey[];
}

const c = (id: string, does: string, ...calls: EndpointKey[]): Control => ({ id, does, calls });

export const CONTROLS: readonly Control[] = [
  // the frame
  c('app.pause', 'Pause all work', 'POST /pause'),
  c('app.resume', 'Resume (top bar, Home notice, Advanced notice)', 'POST /resume'),
  c('app.publishing', 'Choose whether to ask before anything is published', 'PATCH /config'),
  c('app.show_activity', 'Show or hide Activity', 'PATCH /personal'),
  c('app.restart', 'Restart to apply changes (banner)', 'POST /restart'),

  // Home
  c('home.add_request', 'Add request', 'POST /drafts'),
  c('home.draft.answer', 'Answer the Planner\'s question', 'POST /drafts/{id}/revise'),
  c('home.draft.change', 'Change something in the draft', 'POST /drafts/{id}/revise'),
  c('home.draft.start', 'Start', 'POST /drafts/{id}/start'),
  c('home.draft.cancel', 'Cancel the draft', 'DELETE /drafts/{id}'),
  c('home.need.answer', 'Answer a question or finish a to-do', 'POST /questions/{id}/answer'),
  c('home.need.approve', 'Approve, or ask for changes', 'POST /approvals/{step}/decide'),
  c('home.need.try_again', 'Try again, or change the request', 'POST /tickets/{id}/restart'),
  c('home.need.cancel', 'Cancel the request', 'POST /tickets/{id}/cancel'),

  // a request
  c('request.undo', 'Undo this change', 'POST /tickets/{id}/undo'),
  c('request.restart', 'Try again, or change the request', 'POST /tickets/{id}/restart'),
  c('request.cancel', 'Cancel the request', 'POST /tickets/{id}/cancel'),
  c('request.need.answer', 'Answer a question or finish a to-do', 'POST /questions/{id}/answer'),
  c('request.need.approve', 'Approve, or ask for changes', 'POST /approvals/{step}/decide'),

  // projects
  c('projects.add', 'Add a project (a folder, a code host project, an address, or an empty start)', 'POST /projects'),
  c('projects.onboard.ask_again', 'Read the project again', 'POST /projects/{id}/onboard'),
  c('projects.onboard.accept', 'Use this (how the project is checked)', 'POST /projects/{id}/onboard/accept'),
  c('projects.settings.save', 'Save the project\'s checks and notes as a request', 'POST /projects/{id}/manifest'),
  c('projects.stop', 'Stop using this project', 'DELETE /projects/{id}'),

  // Settings
  c('settings.save', 'Save changed settings', 'PATCH /config'),
  c('settings.personal.change', 'Change a personal setting (look, name, notices, formats)', 'PATCH /personal'),
  c('settings.secret.store', 'Store or replace a credential', 'PUT /secrets/{name}'),
  c('settings.secret.test', 'Test a credential', 'POST /secrets/{name}/test'),
  c('settings.secret.remove', 'Remove a credential', 'DELETE /secrets/{name}'),
  c('settings.account.add', 'Add an AI provider account or a code host', 'POST /setup/{step}'),
  c('settings.folders.stop_using', 'Stop using a project folder', 'DELETE /projects/{id}'),
  c('settings.workers.add', 'Add a worker (a one-time code)', 'POST /runners/tokens'),
  c('settings.modules.enable', 'Turn a module on', 'POST /modules/{id}/enable'),
  c('settings.modules.disable', 'Turn a module off', 'POST /modules/{id}/disable'),
  c('settings.backups.make', 'Back up now', 'POST /backups'),
  c('settings.backups.restore', 'Restore a backup', 'POST /backups/{id}/restore'),
  c('settings.history.restore', 'Go back to an earlier version of the settings', 'POST /config/history/{version}/restore'),
  c('settings.about.check_upgrade', 'Check a release file', 'POST /upgrade/check'),
  c('settings.about.approve_upgrade', 'Install the release', 'POST /upgrade/approve'),
  c('settings.restart', 'Restart (Settings)', 'POST /restart'),

  // Advanced
  c('advanced.run.approve', 'Approve, or ask for changes, on a run page', 'POST /approvals/{step}/decide'),
  c('advanced.service.enable', 'Switch a service on', 'POST /services/{id}/enable'),
  c('advanced.service.disable', 'Switch a service off', 'POST /services/{id}/disable'),
  c('advanced.schedule.enable', 'Switch a schedule on', 'POST /schedules/{id}/enable'),
  c('advanced.schedule.disable', 'Switch a schedule off', 'POST /schedules/{id}/disable'),
  c('advanced.schedule.run', 'Run a schedule now', 'POST /schedules/{id}/run'),
  c('advanced.incident.clear', 'Clear a problem', 'POST /incidents/{id}/clear'),
  c('advanced.doctor.repair', 'Repair what the doctor found', 'POST /doctor/{id}/repair'),
  c('advanced.workers.add', 'Add a worker (a one-time code)', 'POST /runners/tokens'),
];

/** Endpoints that change something and have no control in the interface, with the reason. */
export const NO_CONTROL: readonly { call: EndpointKey; reason: string }[] = [
  { call: 'POST /tickets', reason: 'Automation only: a request is made through a draft (home.add_request), which the person can read and change first.' },
  { call: 'POST /projects/{id}/pipelines/{pipeline}/start', reason: 'Automation only: pipelines start themselves or from a schedule (advanced.schedule.run).' },
];

/**
 * The setup server's own addresses (crates/setup), called by the setup pages. They are a second API on a second server, so
 * they are a second table.
 */
export const SETUP_CONTROLS: readonly { id: string; does: string; calls: readonly string[] }[] = [
  { id: 'setup.next', 'does': 'Next, on any page: save what was chosen', calls: ['/api/answers'] },
  { id: 'setup.run', does: 'Check this computer, install, or run a step', calls: ['/api/run'] },
  { id: 'setup.skip', does: 'Skip for now', calls: ['/api/skip'] },
  { id: 'setup.install', does: 'Install mandalia (after the terms)', calls: ['/api/install'] },
  { id: 'setup.credential.store', does: 'Connect an AI provider or a code host with a key', calls: ['/api/credential'] },
  { id: 'setup.credential.remove', does: 'Remove a key', calls: ['/api/credential/remove'] },
  { id: 'setup.program.install', does: 'Install the program an AI provider needs', calls: ['/api/program/install'] },
  { id: 'setup.signin', does: 'Sign in to an AI provider, send the code, or cancel', calls: ['/api/signin', '/api/signin/code', '/api/signin/cancel'] },
  { id: 'setup.folders.choose', does: 'Choose a folder', calls: ['/api/folders'] },
  { id: 'setup.finish', does: 'Open mandalia', calls: ['/api/finish'] },
  { id: 'setup.restart', does: 'Restart the computer', calls: ['/api/restart'] },
];
