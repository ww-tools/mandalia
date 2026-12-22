// Setup (the kernel-side steps) and the provider catalogue. Owned by the setup view.
import type { AccountState, AuthOption, SetupState, SetupStepBody, SetupStepId, SignInState } from '../../types.ts';
import { SETUP_STEPS } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { fail, route } from './types.ts';
import type { Fail, HandlerGroup } from './types.ts';

/** The program the Claude options need, as the kernel names it. */
const PROGRAM = { name: 'claude-code', version: '2.1.352', terms_link: 'https://example.com/program-terms', size: 240_000_000, blocked: null };

// What the kernel's catalogue holds. Practice mode is always on, so it is not something to sign in to and is not here.
const CATALOGUE_RUNTIME: AuthOption[] = [
  { id: 'claude-code.api_key', adapter: 'claude-code', provider: "The provider's metered API", mode: 'api_key', summary: 'Billed for each use to your account with the provider.', recommended: true, not_yet: null, terms_note: null, terms_link: 'https://example.com/api-terms', program: PROGRAM, login: { kind: 'secret', fields: [{ name: 'api_key', label: 'API key' }] }, probe: { description: 'One small request, to prove the key works.' }, revoke_hint: { page: "the provider's console", menu_path: 'Settings, API keys' }, expiry: 'ask' },
  { id: 'claude-code.subscription', adapter: 'claude-code', provider: "The provider's subscription", mode: 'subscription', summary: 'Uses a plan you already pay for.', recommended: false, not_yet: null, terms_note: "Use of this account by an automated tool is covered by the provider's own terms. A step that works with it can read the sign-in.", terms_link: 'https://example.com/terms', program: PROGRAM, login: { kind: 'interactive_command', argv: ['claude', 'auth', 'login'] }, probe: { description: 'The program says whether it is signed in, and until when.' }, revoke_hint: { page: "the provider's account page", menu_path: 'Account, Devices' }, expiry: 'from_probe' },
];
export const CATALOGUE_FORGE: AuthOption[] = [
  { id: 'github.token', adapter: 'github', provider: 'GitHub', mode: 'token', summary: 'A personal access token.', recommended: false, not_yet: null, terms_note: null, terms_link: null, program: null, login: { kind: 'secret', fields: [{ name: 'token', label: 'Token' }] }, probe: { description: 'One request that asks who the token belongs to and what it may do.' }, revoke_hint: { page: 'github.com/settings/tokens', menu_path: 'Settings, Developer settings, Tokens' }, expiry: 'ask' },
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

const PROPOSED = { small: 'small-model', standard: 'large-model', large: 'large-model', reviewer: 'large-model' };

function connect(k: MockKernel, option: AuthOption, id: string): void {
  const checked = option.mode !== 'subscription';
  const account: AccountState = {
    id,
    option: option.id,
    provider: option.provider,
    mode: option.mode,
    probe: { ok: true, identity: 'you@example.com', models: checked ? ['small-model', 'large-model'] : [], meter: 'window', missing: [], message: 'The provider accepted it.' },
    proposed: PROPOSED,
    models_checked: checked,
    standing: { state: 'ok' },
  };
  const known = k.state.setup.accounts.findIndex((a) => a.id === id);
  if (known < 0) k.state.setup.accounts.push(account);
  else k.state.setup.accounts[known] = account;
  mark(k, 'runtime', { state: 'done', summary: 'One AI provider is connected.' });
}

/** The first name no account has: `main`, then `account-2` and so on. */
function freeName(k: MockKernel): string {
  const taken = (name: string): boolean => k.state.setup.accounts.some((a) => a.id === name);
  if (!taken('main')) return 'main';
  let n = 2;
  while (taken(`account-${n}`)) n += 1;
  return `account-${n}`;
}

/** Replaces the sign-in of its account. */
function setSignIn(k: MockKernel, next: SignInState): void {
  k.state.setup.sign_ins = [...k.state.setup.sign_ins.filter((s) => s.account !== next.account), next];
}

function tick(k: MockKernel): void {
  k.state.setup.programs = k.state.setup.programs.map((p) => {
    if (p.state !== 'installing') return p;
    const { name, version, size_bytes, done_bytes } = p;
    if (k.state.ext.get('scenario:programInstallFails') === true) return { name, version, size_bytes, state: 'failed', reason: 'The copy that arrived was not the right one.' };
    const done = done_bytes + size_bytes / 2;
    return done >= size_bytes ? { name, version, size_bytes, state: 'installed' } : { name, version, size_bytes, state: 'installing', done_bytes: done };
  });
  for (const s of k.state.setup.sign_ins) {
    const { account, option } = s;
    if (s.state === 'starting') setSignIn(k, { account, option, state: 'waiting', link: 'https://example.com/sign-in' });
    else if (s.state === 'checking') {
      setSignIn(k, { account, option, state: 'done' });
      const found = CATALOGUE_RUNTIME.find((o) => o.id === option);
      if (found !== undefined) connect(k, found, account);
    }
  }
}

const NOT_SIGNED_IN = 'Not signed in yet.';
const going = (s: SignInState): boolean => s.state === 'starting' || s.state === 'waiting' || s.state === 'checking';
const account = (k: MockKernel, id: string | undefined): AccountState | undefined => k.state.setup.accounts.find((a) => a.id === id);
const noAccount = (): Fail => fail(404, 'not_found', 'There is no such account.');
const notAgreed = (): Fail => fail(422, 'validation_failed', 'Some values are not right.', [{ key: 'accept_terms', message: 'Read the terms and agree to them first.' }]);

/** A code typed for a sign-in, or its end by the person. A sign-in that is over stays as it ended. */
function answerSignIn(k: MockKernel, body: Extract<SetupStepBody, { action: 'sign_in_code' | 'cancel_sign_in' }>): Fail | null {
  if (account(k, body.account) === undefined) return noAccount();
  const signIn = k.state.setup.sign_ins.find((s) => s.account === body.account);
  if (body.action === 'cancel_sign_in') {
    if (signIn !== undefined && going(signIn)) setSignIn(k, { account: signIn.account, option: signIn.option, state: 'cancelled' });
    return null;
  }
  const code = body.code.trim();
  if (code === '') return fail(409, 'conflict', 'That does not look like a sign-in code.');
  if (signIn?.state !== 'waiting') return fail(409, 'conflict', 'No sign-in is waiting for a code.');
  const { account: id, option } = signIn;
  if (code.includes('bad')) setSignIn(k, { account: id, option, state: 'failed', reason: 'The page did not accept that code.' });
  else if (code.includes('slow')) setSignIn(k, { account: id, option, state: 'timed_out' });
  else setSignIn(k, { account: id, option, state: 'checking' });
  return null;
}

/** A key that is tried, and stored only when the provider takes it. */
function addAccount(k: MockKernel, option: AuthOption, body: Extract<SetupStepBody, { action: 'add_account' }>): Fail | null {
  if (option.login.kind !== 'secret') return fail(400, 'bad_request', 'This way to connect has its own sign-in, with no key to paste.');
  const values = Object.values(body.fields).map((v) => v.trim());
  const field = option.login.fields[0]?.name ?? '';
  if (values.length !== 1 || values[0] === '') return fail(422, 'validation_failed', 'Some values are not right.', [{ key: field, message: 'Nothing was given.' }]);
  if ((option.terms_note !== null || option.terms_link !== null) && !body.accept_terms) return notAgreed();
  if (k.state.ext.get('scenario:providerProbeFails') === true || values.some((v) => v.includes('bad'))) return fail(422, 'key_refused', 'The provider refused this key. Nothing was stored.');
  if (values.some((v) => v.includes('nomodel'))) return fail(422, 'no_model_access', 'The key reaches no model.');
  if (values.some((v) => v.includes('offline'))) return fail(503, 'no_connection', 'The provider did not give a usable answer, so the key could not be tried. Check the internet connection and try again in a little while. Nothing was stored.');
  connect(k, option, freeName(k));
  return null;
}

/** Starts signing in. The account is written at once, and says it is not signed in until the sign-in ends well. */
function startSignIn(k: MockKernel, option: AuthOption, body: Extract<SetupStepBody, { action: 'sign_in' }>): Fail | null {
  if (option.login.kind !== 'interactive_command') return fail(400, 'bad_request', 'This way to connect takes a key, not a sign-in.');
  if ((option.terms_note !== null || option.terms_link !== null) && !body.accept_terms) return notAgreed();
  if (!k.state.setup.programs.some((p) => p.name === option.program?.name && p.state === 'installed')) return fail(409, 'conflict', 'The program is not installed yet.');
  const named = account(k, body.account);
  if (body.account !== undefined && named === undefined) return noAccount();
  if (named !== undefined && named.option !== option.id) return fail(409, 'conflict', 'That account connects in another way.');
  let id = named?.id ?? k.state.setup.accounts.find((a) => a.option === option.id && a.standing.state === 'refused' && a.standing.reason === NOT_SIGNED_IN)?.id;
  if (id === undefined) {
    id = freeName(k);
    k.state.setup.accounts.push({ id, option: option.id, provider: option.provider, mode: option.mode, probe: null, proposed: PROPOSED, models_checked: false, standing: { state: 'refused', reason: NOT_SIGNED_IN } });
  }
  if (k.state.setup.sign_ins.some((s) => s.account === id && going(s))) return fail(409, 'conflict', 'A sign-in for this account is already under way.');
  setSignIn(k, { account: id, option: option.id, state: 'starting' });
  return null;
}

/**
 * The AI connection. A key holding "bad" is wrong, "nomodel" reaches no model, "offline" finds no provider. A code
 * holding "bad" is refused and one holding "slow" runs out of time. Neither is kept.
 */
function runtimeAction(k: MockKernel, body: SetupStepBody): Fail | null {
  if (body.step !== 'runtime' || body.action === 'skip') return null;
  if (body.action === 'probe' || body.action === 'map_effort') return account(k, body.account) === undefined ? noAccount() : null;
  if (body.action === 'sign_in_code' || body.action === 'cancel_sign_in') return answerSignIn(k, body);
  const option = CATALOGUE_RUNTIME.find((o) => o.id === body.option);
  if (option === undefined) return fail(404, 'not_found', 'There is no such way to connect.');
  if (option.not_yet !== null) return fail(409, 'conflict', option.not_yet);
  if (body.action === 'add_account') return addAccount(k, option, body);
  if (body.action === 'sign_in') return startSignIn(k, option, body);
  // Installing a program always takes an agreement.
  if (!body.accept_terms) return notAgreed();
  k.state.setup.programs = k.state.setup.programs.map((p) =>
    p.name === option.program?.name && (p.state === 'not_installed' || p.state === 'failed') ? { name: p.name, version: p.version, size_bytes: p.size_bytes, state: 'installing', done_bytes: 0 } : p,
  );
  return null;
}

export const setup: HandlerGroup = [
  // Each look moves an install or a sign-in one step on, as time would.
  route('GET /setup', (_r, k) => {
    tick(k);
    return k.state.setup;
  }),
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
    if (body.step === 'runtime') {
      const refused = runtimeAction(k, body);
      return refused ?? k.state.setup;
    }
    if (body.step === 'forge' && body.action === 'add_connection') {
      if (Object.values(body.fields).some((v) => v.includes('bad'))) return fail(422, 'key_refused', 'The code host refused this token. Nothing was stored.');
      mark(k, 'forge', { state: 'done', summary: 'The code host is connected.' });
      return k.state.setup;
    }
    if (body.action === 'start' || body.action === 'live_run') {
      k.state.setup.prove = { state: 'passed', summary: 'One request went from asked to published.' };
      mark(k, 'prove', { state: 'done', summary: 'The test run passed.' });
      return k.state.setup;
    }
    mark(k, id, { state: 'done', summary: 'Done.' });
    return k.state.setup;
  }),
];
