// Setup (the kernel-side steps) and the provider catalogue. Owned by the setup view.
import type { AuthOption, SetupState, SetupStepId } from '../../types.ts';
import { SETUP_STEPS } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { fail, route } from './types.ts';
import type { HandlerGroup } from './types.ts';

export const CATALOGUE_RUNTIME: AuthOption[] = [
  { id: 'claude-code.api_key', adapter: 'claude-code', provider: "The provider's metered API", mode: 'api_key', terms_note: null, login: { kind: 'secret', fields: [{ name: 'api_key', label: 'API key' }] }, probe: { description: 'One small request, to prove the key works.' }, revoke_hint: { page: "the provider's console", menu_path: 'Settings, API keys' }, expiry: 'none' },
  { id: 'claude-code.subscription', adapter: 'claude-code', provider: "The provider's subscription", mode: 'subscription', terms_note: "Use of a subscription by an automated tool is covered by the provider's own terms. Read them first.", login: { kind: 'interactive_command', argv: ['claude', 'login'] }, probe: { description: 'One small request, and the usage window it reports.' }, revoke_hint: { page: "the provider's account page", menu_path: 'Account, Devices' }, expiry: 'from_probe' },
  { id: 'scripted', adapter: 'scripted', provider: 'Practice mode', mode: 'token', terms_note: null, login: { kind: 'secret', fields: [] }, probe: { description: 'Nothing is sent anywhere.' }, revoke_hint: { page: 'nothing to revoke', menu_path: 'none' }, expiry: 'none' },
];
export const CATALOGUE_FORGE: AuthOption[] = [
  { id: 'github.token', adapter: 'github', provider: 'GitHub', mode: 'token', terms_note: null, login: { kind: 'secret', fields: [{ name: 'token', label: 'Access token' }] }, probe: { description: 'Lists what the token can reach and which permissions are missing.' }, revoke_hint: { page: 'github.com/settings/tokens', menu_path: 'Settings, Developer settings, Tokens' }, expiry: 'ask' },
];

function advance(setup: SetupState): void {
  const next = setup.steps.find((s) => s.status.state === 'todo' || s.status.state === 'failed');
  setup.current = next === undefined ? null : next.id;
  if (next === undefined) setup.first_run = false;
}

function mark(k: MockKernel, step: SetupStepId, status: SetupState['steps'][number]['status']): void {
  const s = k.state.setup.steps.find((x) => x.id === step);
  if (s !== undefined) s.status = status;
  advance(k.state.setup);
}

export const setup: HandlerGroup = [
  route('GET /setup', (_r, k) => k.state.setup),
  route('GET /catalogue', () => ({ runtime: CATALOGUE_RUNTIME, forge: CATALOGUE_FORGE })),
  route('POST /setup/{step}', (r, k) => {
    const step = r.params['step'] ?? '';
    if (!(SETUP_STEPS as readonly string[]).includes(step)) return fail(404, 'not_found', 'There is no such step.');
    const body = r.body;
    const id = step as SetupStepId;
    if (body.action === 'skip') {
      mark(k, id, { state: 'skipped' });
      return k.state.setup;
    }
    if (body.step === 'runtime' && body.action === 'add_account') {
      if (k.state.ext.get('scenario:providerProbeFails') === true || Object.values(body.fields).some((v) => v.includes('bad'))) {
        return fail(422, 'provider_probe_failed', 'The provider did not accept the key.');
      }
      const option = CATALOGUE_RUNTIME.find((o) => o.id === body.option);
      k.state.setup.accounts.push({
        id: `acct-${k.state.setup.accounts.length + 1}`,
        provider: option?.provider ?? 'Provider',
        mode: option?.mode ?? 'api_key',
        probe: { ok: true, identity: 'you@example.com', models: ['small-model', 'large-model'], meter: 'window', missing: [], message: 'The provider accepted it.' },
      });
      mark(k, 'runtime', { state: 'done', summary: 'One AI provider is connected.' });
      return k.state.setup;
    }
    if (body.step === 'forge' && body.action === 'add_connection') {
      if (Object.values(body.fields).some((v) => v.includes('bad'))) return fail(422, 'provider_probe_failed', 'The code host did not accept that.');
      mark(k, 'forge', { state: 'done', summary: 'The code host is connected.' });
      return k.state.setup;
    }
    if (body.action === 'start' || body.action === 'live_run') {
      k.state.setup.prove = { state: 'passed', summary: 'One request went from asked to published.', report_available: true };
      mark(k, 'prove', { state: 'done', summary: 'The test run passed.' });
      return k.state.setup;
    }
    mark(k, id, { state: 'done', summary: 'Done.' });
    return k.state.setup;
  }),
];
