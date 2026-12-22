// Settings: configuration, personal, secrets, roles, themes, modules, backups, about, upgrades, parity.
// Owned by the settings view.
import { mergePersonal } from '../../personal.ts';
import type { BackupInfo, ConfigHistoryEntry, ConfigPatchResponse, ConfigValue, RoleInfo, ThemeInfo } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { validateChanges } from '../schema.ts';
import { iso, nextId } from '../state.ts';
import { fail, paginate, route } from './types.ts';
import type { HandlerGroup, Route } from './types.ts';

function restartKeys(k: MockKernel): string[] {
  const v = k.state.ext.get('restartKeys');
  return Array.isArray(v) ? (v as string[]) : [];
}

function valuesOf(k: MockKernel): ConfigPatchResponse {
  const c = k.state.config;
  return { version: c.version, values: { ...c.values }, locked: { ...c.locked }, fingerprint: `f${c.version.toString(16).padStart(11, '3')}`, restart_needed: [...restartKeys(k)] };
}

const ROLES: RoleInfo[] = [
  { id: 'intake', name: 'Planner', does: 'Turns what you type into a request, with what it is done when.', effort: 'request', workspace: 'read_only', network: 'none', may: ['ask_questions'], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: 0.92, attempts: 41, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: null, cost_at_least: false }, numbers: { brief_budget_bytes: 1200, max_turns: 100, timeout_minutes: 20 } },
  { id: 'onboard', name: 'Project setup', does: 'Reads a new project and proposes how to check it.', effort: 'standard', workspace: 'read_only', network: 'none', may: [], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: 0.88, attempts: 8, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: null, cost_at_least: false }, numbers: { brief_budget_bytes: 1100, max_turns: 100, timeout_minutes: 20 } },
  { id: 'implement', name: 'Builder', does: 'Writes the change on its own branch and runs the tests.', effort: 'request', workspace: 'read_write', network: 'open', may: ['commit', 'run_named_tasks', 'ask_questions', 'report_discovered_work'], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: 0.74, attempts: 96, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: { amount: 0.9, currency: 'USD' }, cost_at_least: true }, numbers: { brief_budget_bytes: 1400, max_turns: 300, timeout_minutes: 60 } },
  { id: 'review', name: 'Reviewer', does: 'Checks a finished change against what was asked, and shows its proof.', effort: 'reviewer', workspace: 'read_only', network: 'none', may: [], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: null, attempts: 63, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: null, cost_at_least: false }, numbers: { brief_budget_bytes: 1050, max_turns: 100, timeout_minutes: 20 } },
  { id: 'diagnose', name: 'Troubleshooter', does: 'Reads what went wrong after a third failed try.', effort: 'large', workspace: 'read_only', network: 'none', may: [], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: null, attempts: 5, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: null, cost_at_least: false }, numbers: { brief_budget_bytes: 1000, max_turns: 100, timeout_minutes: 30 } },
  { id: 'perform', name: 'Task worker', does: 'Does work that ends in a file, such as research or a draft.', effort: 'request', workspace: 'read_only', network: 'open', may: [], account: 'main', model: 'scripted-large', brief: '3f2a9c01b7de', doing: { first_pass_rate: 0.8, attempts: 12, work_failure_rate: 0.1, attempts_per_request: 1.2, cost_per_request: null, cost_at_least: false }, numbers: { brief_budget_bytes: 900, max_turns: 200, timeout_minutes: 45 } },
];

const SETS: [string, string][] = [
  ['pink-and-cream', 'Pink and cream'],
  ['gold-and-rose', 'Gold and rose'],
  ['strawberries-and-cream', 'Strawberries and cream'],
  ['sage-and-cream', 'Sage and cream'],
  ['plum-and-blush', 'Plum and blush'],
  ['linen-and-ink', 'Linen and ink'],
];
const THEMES: ThemeInfo[] = SETS.flatMap(([id, name]) => [
  { id: `${id}-day`, name: `${name}, by day`, scheme: 'light' as const, builtin: true, set: id, failure: null },
  { id: `${id}-lamplight`, name: `${name}, by lamplight`, scheme: 'dark' as const, builtin: true, set: id, failure: null },
]);

const base: HandlerGroup = [
  route('GET /config/schema', (_r, k) => k.state.config.schema),
  route('GET /config', (_r, k) => {
    const out = valuesOf(k);
    // a second window will change the file after this one has read it
    if (k.state.ext.get('configConflictOnce') === true) k.state.ext.set('configConflictOnce', 'armed');
    return { version: out.version, values: out.values, locked: out.locked, fingerprint: out.fingerprint };
  }),
  route('PATCH /config', (r, k) => {
    const c = k.state.config;
    if (k.state.ext.get('configConflictOnce') === 'armed') {
      k.state.ext.set('configConflictOnce', false);
      c.version += 1;
      return fail(409, 'config_changed', 'The settings changed since you opened them.');
    }
    if (r.body.version !== c.version) return fail(409, 'config_changed', 'The settings changed since you opened them.');
    const problems = validateChanges(c.schema, r.body.changes, c.locked);
    if (problems.length > 0) return fail(422, 'validation_failed', 'Some values are not valid.', problems);
    const changes: ConfigHistoryEntry['changes'] = [];
    const restart = restartKeys(k);
    for (const [key, to] of Object.entries(r.body.changes)) {
      const f = c.schema.fields.find((x) => x.key === key);
      const from: ConfigValue = c.values[key] ?? null;
      if (JSON.stringify(from) === JSON.stringify(to)) continue;
      c.values[key] = to;
      changes.push({ key, label: f?.label ?? key, from, to });
      if (f?.needs_restart === true && !restart.includes(key)) restart.push(key);
    }
    if (changes.length > 0) {
      c.version += 1;
      for (const h of c.history) h.current = false;
      c.history.unshift({ version: c.version, at: iso(k.state, 0), who: 'you', summary: `Changed ${changes.map((x) => x.label).join(', ')}.`, changes, current: true });
      k.state.ext.set('restartKeys', restart);
      if (restart.length > 0 && !k.state.banners.some((b) => b.kind === 'restart_needed')) k.state.banners.push({ kind: 'restart_needed', id: 'restart', keys: restart });
      k.audit('config.changed', 'config', `Settings changed: ${changes.map((x) => x.label).join(', ')}.`);
    }
    return valuesOf(k);
  }),
  route('GET /config/history', (r, k) => paginate(k.state.config.history, r.query)),
  route('POST /config/history/{version}/restore', (r, k) => {
    const c = k.state.config;
    const v = Number(r.params['version']);
    const entry = c.history.find((h) => h.version === v);
    if (entry === undefined) return fail(404, 'not_found', 'There is no such version.');
    for (const ch of entry.changes) c.values[ch.key] = ch.from;
    c.version += 1;
    for (const h of c.history) h.current = false;
    c.history.unshift({ version: c.version, at: iso(k.state, 0), who: 'you', summary: `Went back to version ${v}.`, changes: entry.changes.map((x) => ({ ...x, from: x.to, to: x.from })), current: true });
    k.audit('config.restored', 'config', `Settings went back to version ${v}.`);
    return valuesOf(k);
  }),
  route('GET /personal', (_r, k) => k.state.personal),
  route('PATCH /personal', (r, k) => {
    k.state.personal = mergePersonal(k.state.personal, r.body);
    k.audit('personal.changed', 'personal', 'Your look and name were changed.');
    return k.state.personal;
  }),
  route('GET /secrets', (r, k) => paginate(k.state.secrets, r.query)),
  route('PUT /secrets/{name}', (r, k) => {
    const s = k.state.secrets.find((x) => x.name === r.params['name']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such credential.');
    // As the kernel does, the value is tried first: one the provider turns down is not stored.
    if (typeof r.body !== 'string' || r.body.trim() === '') return fail(422, 'validation_failed', 'The value was empty.');
    if (r.body.includes('bad')) return fail(422, 'key_refused', 'The provider refused this key. Nothing was stored.');
    if (r.body.includes('nomodel')) return fail(422, 'no_model_access', 'The key reaches no model. Nothing was stored.');
    if (r.body.includes('offline')) return fail(503, 'no_connection', 'The provider did not give a usable answer, so the key could not be tried. Check the internet connection and try again in a little while. Nothing was stored.');
    k.state.badSecrets.delete(s.name);
    s.set = true;
    s.last_tested = null;
    k.audit('secret.set', s.name, `The credential ${s.label} was replaced.`);
    return s;
  }),
  route('POST /secrets/{name}/test', (r, k) => {
    const s = k.state.secrets.find((x) => x.name === r.params['name']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such credential.');
    if (!s.set) return fail(404, 'not_found', 'There is no such credential.');
    const ok = !k.state.badSecrets.has(s.name);
    const at = iso(k.state, 0);
    const message = ok ? 'The provider accepted it.' : 'The provider did not accept it.';
    s.last_tested = { at, ok, message };
    return { name: s.name, ok, message, at };
  }),
  route('DELETE /secrets/{name}', (r, k) => {
    const s = k.state.secrets.find((x) => x.name === r.params['name']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such credential.');
    s.set = false;
    s.last_tested = null;
    k.state.badSecrets.delete(s.name);
    return { removed: s.name };
  }),
  route('GET /roles', (r) => paginate(ROLES, r.query)),
  route('GET /themes', (r) => paginate(THEMES, r.query)),
  route('GET /modules', (r, k) => paginate(k.state.modules, r.query)),
  route('POST /modules/{id}/enable', (r, k) => {
    const m = k.state.modules.find((x) => x.id === r.params['id']);
    if (m === undefined) return fail(404, 'not_found', 'There is no such module.');
    m.enabled = true;
    m.state = m.permissions.length === 0 ? 'ui_only' : 'running';
    return m;
  }),
  route('POST /modules/{id}/disable', (r, k) => {
    const m = k.state.modules.find((x) => x.id === r.params['id']);
    if (m === undefined) return fail(404, 'not_found', 'There is no such module.');
    m.enabled = false;
    m.state = 'stopped';
    return m;
  }),
  route('GET /backups', (r, k) => paginate(k.state.backups, r.query)),
  route('POST /backups', (_r, k) => {
    if (k.state.ext.get('scenario:backupFails') === true) return fail(500, 'backup_failed', 'There is no room for a backup.');
    const b: BackupInfo = { id: nextId(k.state, 'BK', 10), at: iso(k.state, 0), size_bytes: 48_210_000, kind: 'manual', verified: false };
    k.state.backups.unshift(b);
    k.audit('backup.created', b.id, 'A backup was made.');
    return b;
  }),
  route('POST /backups/{id}/restore', (r, k) => {
    if (!k.state.backups.some((b) => b.id === r.params['id'])) return fail(404, 'not_found', 'There is no such backup.');
    k.audit('backup.restored', r.params['id'] ?? '', 'A backup was restored.');
    return { restart_needed: true };
  }),
  route('GET /about', (_r, k) => ({
    version: k.state.instance.version,
    engine_digest: k.state.instance.engine_digest,
    settings_fingerprint: k.state.instance.settings_fingerprint,
    flags: { scripted_runtime: true, local_code_host: true, upgrades_fetched: false, signed: false },
    upgrade: k.state.upgrade,
    report_available: true,
    checks: [],
    licences: [{ name: 'mandalia', licence: 'All rights reserved' }],
  })),
  route('POST /upgrade/check', (r, k) => {
    if (k.state.ext.get('scenario:upgradeRefused') === true || r.body.path.includes('wrong')) {
      k.state.upgrade = { state: 'refused', reason: 'That file is not a mandalia release.' };
      return fail(422, 'upgrade_refused', 'That file is not a mandalia release.');
    }
    k.state.upgrade = { state: 'available', version: '0.5.0', notes: 'A faster board and fixes.', needs_approval: true };
    return k.state.upgrade;
  }),
  route('POST /upgrade/approve', (_r, k) => {
    k.state.upgrade = { state: 'applying', version: '0.5.0' };
    return k.state.upgrade;
  }),
  route('GET /parity', () => ({
    rows: [
      { command: 'mandalia project add', surface: 'cli', control: 'projects.add', automation_only: null },
      { command: 'POST /drafts', surface: 'api', control: 'home.add_request', automation_only: null },
      { command: 'mandalia serve', surface: 'cli', control: null, automation_only: 'It starts the kernel itself.' },
      { command: 'mandalia runner', surface: 'cli', control: null, automation_only: 'It runs on another computer.' },
    ],
  })),
];

// Restarting drains and starts again; the keys that waited for it are applied.
const restart: Route = route('POST /restart', (_r, k) => {
  k.state.ext.set('restartKeys', []);
  k.state.banners = k.state.banners.filter((b) => b.kind !== 'restart_needed');
  k.audit('kernel.restarted', 'kernel', 'mandalia restarted.');
  return { restarting: true };
});
export const settings: HandlerGroup = [...base, restart];
