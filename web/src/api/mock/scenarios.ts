// Named scenarios: how the mock kernel starts out, or what goes wrong. `error:<code>` fails every request with
// that error code, so a view can be shown in each of its error states.
import { ERROR_CODES } from '../types.ts';
import type { ErrorCode } from '../types.ts';
import { ticketFromSeed } from './seed.ts';
import type { MockKernel } from './kernel.ts';
import { nextId } from './state.ts';

const SCENARIOS = [
  'default',
  'empty',
  'busy',
  'firstRun',
  'paused',
  'kernelDown',
  'notSignedIn',
  'serverError',
  'configConflict',
  'intakeFails',
  'onboardFails',
  'providerProbeFails',
  'upgradeRefused',
  'backupFails',
] as const;
type BaseScenario = (typeof SCENARIOS)[number];
export type ScenarioName = BaseScenario | `error:${ErrorCode}`;

export function isScenario(name: string): name is ScenarioName {
  return (SCENARIOS as readonly string[]).includes(name) || (name.startsWith('error:') && (ERROR_CODES as readonly string[]).includes(name.slice(6)));
}

export function allScenarioNames(): ScenarioName[] {
  return [...SCENARIOS, ...ERROR_CODES.map((c) => `error:${c}` as const)];
}

const STATUS_OF: Record<ErrorCode, number> = {
  not_signed_in: 401,
  forbidden: 403,
  not_found: 404,
  conflict: 409,
  config_changed: 409,
  validation_failed: 422,
  bad_request: 400,
  kernel_unreachable: 503,
  kernel_not_ready: 503,
  server_error: 500,
  paused: 409,
  duplicate_request: 409,
  draft_failed: 422,
  folder_missing: 404,
  folder_not_allowed: 422,
  project_exists: 409,
  address_unreachable: 502,
  onboard_failed: 422,
  key_refused: 422,
  no_model_access: 422,
  no_connection: 503,
  code_not_copied: 422,
  not_available_yet: 501,
  busy: 503,
  setup_step_failed: 500,
  upgrade_refused: 422,
  backup_failed: 500,
  restore_failed: 500,
  module_failed: 500,
  unknown_error: 500,
};

function isErrorScenario(name: ScenarioName): name is `error:${ErrorCode}` {
  return name.startsWith('error:');
}

export function applyScenario(k: MockKernel, name: ScenarioName): void {
  const s = k.state;
  if (isErrorScenario(name)) {
    const code = name.slice(6) as ErrorCode;
    k.failEvery(/^\/(?!stream$)/, STATUS_OF[code], code, `The mock kernel was told to fail with ${code}.`);
    return;
  }
  switch (name) {
    case 'default':
      return;
    case 'empty':
      s.projects = [];
      s.tickets = [];
      s.needsYou = [];
      s.activity = [];
      s.spending = { spent: 0, limit: 10, currency: 'USD' };
      return;
    case 'busy': {
      for (let i = 0; i < 60; i++) {
        const project = ['my-site', 'shop-api', 'docs'][i % 3] ?? 'docs';
        const column = (['asked', 'asked', 'building', 'checking', 'done_today'] as const)[i % 5] ?? 'asked';
        const stage = column === 'done_today' ? 'published' : column === 'building' ? 'writing' : column === 'checking' ? 'checking' : 'asked';
        s.tickets.push(
          ticketFromSeed(
            { id: nextId(s, 'BUSY'), project, title: `Request number ${i + 1} on ${project}`, stage, column, who: column === 'asked' ? null : 'implement', minutes: 10 + i * 7, effort: 'standard', ...(column === 'done_today' ? { published: true } : {}) },
            s,
          ),
        );
      }
      for (let i = 0; i < 60; i++) {
        s.activity.push({ seq: 900 - i, at: new Date(s.now.getTime() - (400 + i * 9) * 60000).toISOString(), actor: null, sentence: `Step ${i + 1} of the busy day finished on ${['my-site', 'shop-api', 'docs'][i % 3] ?? 'docs'}.`, project: ['my-site', 'shop-api', 'docs'][i % 3] ?? 'docs', project_name: ['my-site', 'shop-api', 'docs'][i % 3] ?? 'docs', ticket: null, detail: null });
      }
      return;
    }
    case 'firstRun':
      s.firstRun = true;
      s.setup.first_run = true;
      s.setup.current = 'runtime';
      s.setup.steps = s.setup.steps.map((x) => ({ ...x, status: { state: 'todo' } }));
      s.setup.accounts = [];
      s.setup.programs = s.setup.programs.map(({ name, version }) => ({ name, version, size_bytes: 240_000_000, state: 'not_installed' }));
      s.setup.prove = { state: 'not_started' };
      s.projects = [];
      s.tickets = [];
      s.needsYou = [];
      s.activity = [];
      return;
    case 'paused':
      s.paused = true;
      return;
    case 'kernelDown':
      k.down = true;
      return;
    case 'notSignedIn':
      k.failEvery(/.*/, 401, 'not_signed_in', 'Open mandalia from its icon.');
      return;
    case 'serverError':
      k.failEvery(/^\/(?!stream$)/, 500, 'server_error', 'The mock kernel was told to fail.');
      return;
    case 'configConflict':
      s.ext.set('configConflictOnce', true);
      return;
    case 'intakeFails':
    case 'onboardFails':
    case 'providerProbeFails':
    case 'upgradeRefused':
    case 'backupFails':
      s.ext.set(`scenario:${name}`, true);
      return;
  }
}
