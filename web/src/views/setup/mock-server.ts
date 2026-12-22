// A mock of the setup server (crates/setup/src/wizard.rs), for tests of the setup pages. It answers the same
// addresses with the same shapes, keeps its state in memory, and has knobs for what goes wrong: a missing engine, a
// refused administrator prompt, a restart in the middle, a closed window, a rejected key. It never holds a secret:
// it keeps only the fingerprint, as the real server does. Imported by tests only, never by the application.
import { createWizardClient } from './client.ts';
import type { WizardApi } from './client.ts';
import { folderTextProblem, installTarget } from './folderCheck.ts';
import type {
  Answers,
  AuthOption,
  Check,
  CredentialReply,
  DepReport,
  JobView,
  Listing,
  OptionKind,
  SecretMeta,
  SetupRecord,
  StepId,
  StepRecord,
  WizardView,
} from './types.ts';
import { STEP_IDS } from './types.ts';
import type { SignInState } from '../../api/types.ts';

export interface Knobs {
  /** The container engine: found, installed but stopped, missing, or missing and needing a restart after install. */
  engine: 'running' | 'stopped' | 'missing' | 'restart';
  /** What the administrator prompt answers. */
  elevation: 'granted' | 'refused';
  preflight: 'pass' | 'fail';
  prove: 'pass' | 'fail';
  /** How many looks at a running step it takes to finish. */
  ticks: number;
  /** How many answers fail while the computer restarts. */
  outage: number;
  /** Whether the server names this release and the account (proposed fields). */
  extras: boolean;
  /** The server has no address for restarting the computer (it is a proposed address). */
  noRestartAddress: boolean;
  /** The system check answers, but has found nothing to say. */
  emptyChecks: boolean;
  /** Whether the server can install the vendor's program and sign in with it (proposed). */
  ai: boolean;
}

export interface MockWizardOptions extends Partial<Knobs> {
  os?: string;
  installed?: boolean;
  /** Start with these steps already done, as after an earlier visit. */
  done?: readonly StepId[];
  currentPage?: string;
}

export interface MockWizard {
  client: WizardApi;
  fetch: (input: string, init?: RequestInit) => Promise<Response>;
  knobs: Knobs;
  /** Every request, in order. A body is kept as text so a test can search it. */
  calls: { path: string; method: string; body: string }[];
  /** The setup program stops answering (its window was closed), or answers again. */
  setDown: (down: boolean) => void;
  /** The session is no longer this window's. */
  setSignedOut: (out: boolean) => void;
  /** The next request to this address fails with this status and message. */
  failNext: (path: string, status: number, message?: string) => void;
  isFinished: () => boolean;
  /** What the server holds, for a test to read. */
  snapshot: () => WizardView;
  /** Everything a response ever carried, as one text, to search for a canary. */
  everythingSent: () => string;
}

const CATALOGUE: AuthOption[] = [
  {
    id: 'ai.api_key',
    kind: 'runtime',
    adapter: 'ai',
    provider: 'A provider',
    mode: 'api_key',
    label: 'API key',
    summary: 'A key for the provider\'s metered service.',
    terms_note: '',
    field_label: 'API key',
    how_to: 'Create a key in the provider\'s console, then paste it here.',
    revoke_hint: 'the provider\'s console, under API keys',
    expiry: 'none',
    recommended: true,
  },
  {
    id: 'ai.subscription',
    kind: 'runtime',
    adapter: 'ai',
    provider: 'A provider',
    mode: 'subscription',
    label: 'Subscription login',
    summary: 'Use your own subscription.',
    terms_note: 'Using a subscription from an automated tool is covered by the provider\'s own terms. Read them first.',
    terms_link: 'https://example.com/terms',
    program: 'ai-tool',
    field_label: '',
    how_to: '',
    revoke_hint: 'the provider\'s account page, under Devices',
    expiry: 'from_probe',
  },
  {
    id: 'host.token',
    kind: 'forge',
    adapter: 'host',
    provider: 'A code host',
    mode: 'token',
    label: 'Access token',
    summary: 'A token that can reach your projects.',
    terms_note: '',
    field_label: 'Access token',
    how_to: 'Create a token with access to your projects, then paste it here.',
    revoke_hint: 'the code host\'s settings, under Tokens',
    expiry: 'ask',
  },
];

const TREE: Record<string, string[]> = {
  'C:\\': ['Users', 'Projects', 'Windows'],
  'C:\\Users': ['you'],
  'C:\\Users\\you': ['code', 'Documents', 'mandalia'],
  'C:\\Users\\you\\code': ['my-site', 'shop-api'],
  'C:\\Users\\you\\code\\my-site': [],
  'C:\\Users\\you\\code\\shop-api': [],
};

function parentOf(path: string): string {
  if (path === '' || /^[A-Za-z]:\\$/.test(path)) return '';
  const cut = path.lastIndexOf('\\');
  return cut <= 2 ? path.slice(0, 3) : path.slice(0, cut);
}

function engineReport(knobs: Knobs, state: DepReport['state']): DepReport {
  const plan: DepReport['plan'] =
    state === 'stopped'
      ? [{ type: 'start_engine', name: 'Container Engine', wait_seconds: 60 }]
      : [
          { type: 'enable_os_feature', id: 'wsl', name: 'the Linux subsystem', command: ['dism', '/online', '/enable-feature'] },
          { type: 'run_installer', id: 'engine', name: 'Container Engine', file_name: 'installer.exe', args: ['install', '--quiet'] },
          ...(knobs.engine === 'restart' ? ([{ type: 'restart', why: 'The Linux subsystem needs a restart.' }] as const) : []),
        ];
  return {
    engine_id: 'engine',
    name: 'Container Engine',
    state,
    version: state === 'running' ? '27.1' : '',
    plan: state === 'running' || state === 'restart_needed' ? [] : plan,
    plan_text:
      state === 'running' || state === 'restart_needed'
        ? []
        : state === 'stopped'
          ? ['Start Container Engine and wait up to 60 seconds for it to answer']
          : ['Turn on the Linux subsystem. Runs with administrator rights.', 'Install Container Engine. Runs with administrator rights.', ...(knobs.engine === 'restart' ? ['Restart the computer. The Linux subsystem needs a restart.'] : [])],
    licence_url: 'https://example.com/licence',
    licence_note: 'Container Engine has its own licence terms.',
    needs_terms: state === 'missing',
  };
}

function pass(id: string, title: string, detail: string): Check {
  return { id, title, verdict: 'pass', detail, fix: '' };
}

export function createMockWizard(options: MockWizardOptions = {}): MockWizard {
  const knobs: Knobs = {
    engine: options.engine ?? 'running',
    elevation: options.elevation ?? 'granted',
    preflight: options.preflight ?? 'pass',
    prove: options.prove ?? 'pass',
    ticks: options.ticks ?? 2,
    outage: options.outage ?? 2,
    extras: options.extras ?? true,
    noRestartAddress: options.noRestartAddress ?? false,
    emptyChecks: options.emptyChecks ?? false,
    ai: options.ai ?? false,
  };
  const os = options.os ?? 'windows';
  const defaultInstall = 'C:\\Users\\you\\AppData\\Local\\Programs';
  const defaultProjects = 'C:\\Users\\you\\mandalia';
  const answers: Answers = {
    schema: 1,
    folders: { install: '', projects: '', repositories: [] },
    instance: { name: 'home', listen: '127.0.0.1:7700', start_at_login: true, parallel_steps: 4 },
    dependencies: { install_missing: false, accept_terms: false },
    runtime_account: [],
    forge: [],
    runner: { capacity: 8 },
    look: { theme: 'default-dark', brand: 'mandalia' },
    project: { url: '' },
  };
  const steps: StepRecord[] = STEP_IDS.map((id) => ({ id, status: options.done?.includes(id) === true ? 'done' : 'pending', checks: [] }));
  const record: SetupRecord = { schema: 1, answers, steps, dependency: null, terms: [], resume_pending: false };
  let engine: DepReport['state'] = knobs.engine === 'running' ? 'running' : knobs.engine === 'stopped' ? 'stopped' : 'missing';
  const credentials: SecretMeta[] = [];
  const ai: NonNullable<WizardView['ai']> = { programs: [{ name: 'ai-tool', version: '1.0.0', size_bytes: 240_000_000, state: 'not_installed' }], sign_ins: [], accounts: [] };
  const changes: string[] = [];
  let installed = options.installed ?? false;
  const job: JobView = { running: false, what: '', error: '', log: [] };
  let pending: (() => void) | null = null;
  let ticksLeft = 0;
  let down = false;
  let signedOut = false;
  let finished = false;
  const failures: { path: string; status: number; message: string }[] = [];
  let outageLeft = 0;
  const calls: MockWizard['calls'] = [];
  const sent: string[] = [];

  const stepOf = (id: StepId): StepRecord => {
    const found = steps.find((s) => s.id === id);
    if (found === undefined) throw new Error(`no step ${id}`);
    return found;
  };
  const finish = (id: StepId, status: StepRecord['status'], checks: Check[]): void => {
    const s = stepOf(id);
    s.status = status;
    s.checks = checks;
  };

  const installTargetNow = (): string => installTarget(answers.folders.install === '' ? defaultInstall : answers.folders.install, 'windows');

  const runStep = (id: StepId): void => {
    switch (id) {
      case 'folders': {
        const bad = answers.folders.repositories.find((r) => r.includes('missing'));
        finish(id, bad === undefined ? 'done' : 'failed', [
          pass('folders.app', 'The application folder', `mandalia can go in ${installTargetNow()}. It has 212 GB free.`),
          pass('folders.projects', 'The projects folder', 'It does not exist yet and can be made.'),
          ...(bad === undefined ? [] : [{ id: 'folders.repo', title: 'A project folder', verdict: 'fail' as const, detail: `${bad} does not exist.`, fix: 'Choose a folder that exists, or remove it.' }]),
        ]);
        return;
      }
      case 'preflight':
        if (knobs.emptyChecks) {
          finish(id, 'pending', []);
          return;
        }
        finish(
          id,
          knobs.preflight === 'pass' ? 'done' : 'failed',
          knobs.preflight === 'pass'
            ? [pass('platform', 'This computer', 'It is supported.'), pass('disk', 'Space', '212 GB free; 1 GB needed.')]
            : [pass('platform', 'This computer', 'It is supported.'), { id: 'ports', title: 'The port', verdict: 'fail', detail: 'Port 7700 is used by another program.', fix: 'Choose another port on the Name and port page.' }],
        );
        return;
      case 'dependencies':
        record.dependency = engineReport(knobs, engine);
        if (engine === 'running') finish(id, 'done', [pass('engine', 'Container engine', 'It is installed and running.')]);
        else if (engine === 'restart_needed') finish(id, 'pending', [{ id: 'engine', title: 'Container engine', verdict: 'warn', detail: 'Waiting for a restart.', fix: 'Restart your computer.' }]);
        else finish(id, 'failed', [{ id: 'engine', title: 'Container engine', verdict: 'fail', detail: engine === 'missing' ? 'None was found.' : 'It is not running.', fix: 'Use the button on this page.' }]);
        return;
      case 'instance':
        installed = true;
        changes.push(`Made the folder ${installTargetNow()}`, 'Added mandalia to the PATH', 'Made the instance folder C:\\Users\\you\\AppData\\Local\\mandalia\\home');
        finish(id, 'done', [pass('instance.config', 'Settings', 'They are written.'), pass('instance.ready', 'mandalia', 'It answered.')]);
        return;
      case 'runtime':
      case 'forge':
        finish(id, 'done', [pass(`${id}.ok`, id === 'runtime' ? 'AI provider' : 'Code host', 'Ready.')]);
        return;
      case 'runners':
      case 'look':
      case 'project':
        finish(id, 'done', []);
        return;
      case 'prove':
        job.log.push('Starting the test run', 'One request goes from asked to published');
        finish(
          id,
          knobs.prove === 'pass' ? 'done' : 'failed',
          knobs.prove === 'pass' ? [pass('prove.smoke', 'The test run', 'One request went from asked to published.')] : [{ id: 'prove.smoke', title: 'The test run', verdict: 'fail', detail: 'The test run stopped at the check step.', fix: 'Run it again.' }],
        );
        return;
    }
  };

  const startJob = (what: string, work: () => void): void => {
    job.running = true;
    job.what = what;
    job.error = '';
    job.log = [`Started ${what}`];
    pending = work;
    ticksLeft = knobs.ticks;
  };

  const tickJob = (): void => {
    if (!job.running) return;
    ticksLeft -= 1;
    job.log.push(`Working on ${job.what} (${knobs.ticks - ticksLeft} of ${knobs.ticks})`);
    if (ticksLeft <= 0) {
      pending?.();
      pending = null;
      job.running = false;
    }
  };

  const setSignIn = (next: SignInState): void => {
    ai.sign_ins = [...ai.sign_ins.filter((s) => s.account !== next.account), next];
  };

  const view = (): WizardView => {
    const dir = installTargetNow();
    const base: WizardView = {
      version: '0.3.0',
      os,
      sandbox: false,
      installed,
      default_install: defaultInstall,
      default_projects: defaultProjects,
      projects_dir: answers.folders.projects === '' ? defaultProjects : answers.folders.projects,
      install_dir: installed ? dir : dir,
      instance_dir: `C:\\Users\\you\\AppData\\Local\\mandalia\\${answers.instance.name}`,
      report_path: `${dir}\\report`,
      state: JSON.parse(JSON.stringify(record)) as SetupRecord,
      options: CATALOGUE,
      notes: [{ kind: 'runtime', text: 'A login through a cloud service is not offered in this version.' }],
      credentials: JSON.parse(JSON.stringify(credentials)) as SecretMeta[],
      changes: [...changes],
      job: JSON.parse(JSON.stringify(job)) as JobView,
    };
    if (knobs.extras) {
      base.release = { version: '0.3.0', engine_digest: 'sha256:4f2a9c1d77e0b3a56c8d' };
      base.account_name = 'Wren';
    }
    if (knobs.ai) {
      // Each look moves an install or a sign-in one step on.
      ai.programs = ai.programs.map((p) => (p.state === 'installing' ? { name: p.name, version: p.version, size_bytes: p.size_bytes, state: 'installed' } : p));
      for (const s of ai.sign_ins) {
        const { account, option } = s;
        if (s.state === 'starting') setSignIn({ account, option, state: 'waiting', link: 'https://example.com/sign-in' });
        else if (s.state === 'checking') {
          setSignIn({ account, option, state: 'done' });
          answers.runtime_account.push({ id: account, option, accept_terms: true, secret: '' });
          ai.accounts.push({ id: account, standing: { state: 'ok' }, proposed: { small: 'small-model', standard: 'large-model', large: 'large-model', reviewer: 'large-model' }, models_checked: false });
        }
      }
      base.state = JSON.parse(JSON.stringify(record)) as SetupRecord;
      base.ai = JSON.parse(JSON.stringify(ai)) as NonNullable<WizardView['ai']>;
    }
    if (options.currentPage !== undefined) base.current_page = options.currentPage;
    return base;
  };

  const reply = (status: number, body: unknown): Response => {
    const text = JSON.stringify(body);
    sent.push(text);
    return new Response(text, { status, headers: { 'Content-Type': 'application/json' } });
  };
  const problem = (status: number, message: string): Response => reply(status, { error: message });

  const validate = (a: Answers): string[] => {
    const out: string[] = [];
    for (const [what, text] of [
      ['where to install', a.folders.install],
      ['projects folder', a.folders.projects],
    ] as const) {
      if (text !== '') {
        const p = folderTextProblem(text, 'windows');
        if (p !== null) out.push(`${what}: ${p === 'relative' ? 'write the whole folder, starting from the drive' : p === 'parent' ? 'write the folder without ".." in it' : p === 'network' ? 'choose a folder on this computer, not on the network' : 'the folder is too long or has characters a folder cannot have'}`);
      }
    }
    a.folders.repositories.forEach((r, i) => {
      if (folderTextProblem(r, 'windows') !== null) out.push(`project folder ${i + 1}: write the whole folder, starting from the drive`);
    });
    if (!/^[a-z][a-z0-9-]{0,31}$/.test(a.instance.name)) out.push('instance name: use 1 to 32 lower-case letters, digits or hyphens, starting with a letter');
    if (!/^127\.0\.0\.1:\d{1,5}$/.test(a.instance.listen)) out.push('listen address: write it as 127.0.0.1:7700');
    if (a.instance.parallel_steps < 1 || a.instance.parallel_steps > 16) out.push('parallel agent steps: choose 1 to 16');
    if (a.runner.capacity < 1 || a.runner.capacity > 64) out.push('runner capacity: choose 1 to 64');
    if (a.look.brand === '' || a.look.brand.length > 40) out.push('name shown in the dashboard: use 1 to 40 characters');
    return out;
  };

  const folders = (path: string): Listing => {
    const places = [
      { label: 'Your user folder', path: 'C:\\Users\\you' },
      { label: 'Drive C:', path: 'C:\\' },
    ];
    if (path === '') return { path: '', parent: '', folders: [], more: false, places, note: '' };
    const inside = TREE[path];
    return { path, parent: parentOf(path), folders: inside ?? [], more: false, places, note: inside === undefined ? 'That folder is not on this computer.' : '' };
  };

  const handle = (path: string, method: string, text: string): Response => {
    const body: unknown = text === '' ? null : JSON.parse(text);
    const asRecord = (body ?? {}) as Record<string, unknown>;
    if (method === 'GET') {
      if (path === '/api/state') {
        tickJob();
        return reply(200, view());
      }
      return problem(404, 'There is no such address.');
    }
    switch (path) {
      case '/api/answers': {
        const incoming = body as Answers;
        const problems = validate(incoming);
        if (problems.length > 0) return problem(422, problems.join(' '));
        Object.assign(answers, { ...incoming, runtime_account: answers.runtime_account, forge: answers.forge });
        return reply(200, { ok: true });
      }
      case '/api/folders':
        return reply(200, folders(typeof asRecord['path'] === 'string' ? asRecord['path'] : ''));
      case '/api/run': {
        if (job.running) return problem(409, 'Another step is still running.');
        const id = STEP_IDS.find((s) => s === asRecord['step']);
        if (id === undefined) return problem(400, 'There is no such step.');
        startJob(id, () => {
          runStep(id);
        });
        return reply(200, { ok: true });
      }
      case '/api/skip': {
        const id = STEP_IDS.find((s) => s === asRecord['step']);
        if (id === undefined || !['runtime', 'forge', 'project'].includes(id)) return problem(400, 'That step cannot be skipped.');
        stepOf(id).status = 'skipped';
        return reply(200, { ok: true });
      }
      case '/api/install': {
        if (job.running) return problem(409, 'Another step is still running.');
        startJob('install', () => {
          if (knobs.elevation === 'refused') {
            job.error = 'Administrator rights were refused. Nothing was changed.';
            return;
          }
          if (knobs.engine === 'restart') {
            engine = 'restart_needed';
            record.resume_pending = true;
            changes.push('Turned on the Linux subsystem');
          } else {
            engine = 'running';
            changes.push('Installed Container Engine');
          }
          runStep('dependencies');
        });
        return reply(200, { ok: true });
      }
      case '/api/program/install': {
        if (!knobs.ai) return problem(404, 'There is no such address.');
        if (asRecord['accept_terms'] !== true) return problem(422, 'Accept the note for this option first.');
        ai.programs = ai.programs.map((p) => (p.state === 'not_installed' ? { name: p.name, version: p.version, size_bytes: p.size_bytes, state: 'installing', done_bytes: 0 } : p));
        return reply(200, { ok: true });
      }
      case '/api/signin':
      case '/api/signin/code':
      case '/api/signin/cancel': {
        if (!knobs.ai) return problem(404, 'There is no such address.');
        const account = String(asRecord['account']);
        if (path === '/api/signin') {
          if (asRecord['accept_terms'] !== true) return problem(422, 'Accept the note for this option first.');
          setSignIn({ account, option: String(asRecord['option']), state: 'starting' });
          return reply(200, { ok: true });
        }
        const signIn = ai.sign_ins.find((s) => s.account === account);
        if (signIn === undefined) return problem(422, 'No sign-in is going on.');
        const { option } = signIn;
        if (path === '/api/signin/cancel') setSignIn({ account, option, state: 'cancelled' });
        else if (String(asRecord['code']).includes('bad')) setSignIn({ account, option, state: 'failed', reason: 'The page did not accept that code.' });
        else setSignIn({ account, option, state: 'checking' });
        return reply(200, { ok: true });
      }
      case '/api/credential': {
        const kind = asRecord['kind'] as OptionKind;
        const option = CATALOGUE.find((o) => o.id === asRecord['option']);
        const value = typeof asRecord['value'] === 'string' ? asRecord['value'] : '';
        const account = typeof asRecord['account'] === 'string' ? asRecord['account'] : '';
        if (option === undefined) return problem(422, 'There is no such option.');
        if (option.terms_note !== '' && asRecord['accept_terms'] !== true) return problem(422, 'Accept the note for this option first.');
        if (value.includes('nomodel')) {
          const outcome = { result: 'rejected' as const, reason: 'The key reaches no model.', why: 'no_model_access' as const };
          return reply(200, { stored: false, message: outcome.reason, outcome });
        }
        if (value.includes('offline')) {
          const outcome = { result: 'unreachable' as const, reason: 'The provider did not answer.' };
          return reply(200, { stored: false, message: outcome.reason, outcome });
        }
        if (value.includes('bad')) {
          const outcome = { result: 'rejected' as const, reason: 'The provider did not accept that key. Check it and paste it again.' };
          const out: CredentialReply = { stored: false, message: outcome.reason, outcome };
          return reply(200, out);
        }
        const outcome = { result: 'proven' as const, identity: 'you@example.com', reach: ['small', 'large'], note: '' };
        (kind === 'runtime' ? answers.runtime_account : answers.forge).push({ id: account, option: option.id, accept_terms: asRecord['accept_terms'] === true, secret: `secret:${kind}.${account}` });
        credentials.push({ name: `${kind}.${account}`, kind, account, option: option.id, fingerprint: 'ab12cd34', set_at: 1, last_probe: outcome, last_probe_at: 1, revoke_hint: option.revoke_hint, expiry: option.expiry });
        changes.push(`Stored a key named ${kind}.${account}`);
        const out: CredentialReply = { stored: true, message: 'Accepted by the provider as you@example.com.', outcome };
        return reply(200, out);
      }
      case '/api/credential/remove': {
        const kind = asRecord['kind'] as OptionKind;
        const account = asRecord['account'];
        const list = kind === 'runtime' ? answers.runtime_account : answers.forge;
        const at = list.findIndex((a) => a.id === account);
        if (at < 0) return problem(422, 'There is no such account.');
        list.splice(at, 1);
        const meta = credentials.findIndex((c) => c.kind === kind && c.account === account);
        if (meta >= 0) credentials.splice(meta, 1);
        return reply(200, { ok: true });
      }
      case '/api/finish':
        finished = true;
        return reply(200, { ok: true });
      case '/api/restart':
        if (knobs.noRestartAddress) return problem(404, 'There is no such address.');
        outageLeft = knobs.outage;
        return reply(200, { ok: true });
      default:
        return problem(404, 'There is no such address.');
    }
  };

  const fetchFn: MockWizard['fetch'] = (input, init) => {
    const method = init?.method ?? 'GET';
    const text = typeof init?.body === 'string' ? init.body : '';
    calls.push({ path: input, method, body: text });
    if (down || finished) return Promise.reject(new TypeError('Failed to fetch'));
    if (outageLeft > 0) {
      outageLeft -= 1;
      if (outageLeft === 0) {
        // The computer is back: the engine is there, and setup resumes.
        engine = 'running';
        record.resume_pending = false;
        runStep('dependencies');
      }
      return Promise.reject(new TypeError('Failed to fetch'));
    }
    const failure = failures.findIndex((f) => f.path === input);
    if (failure >= 0) {
      const [f] = failures.splice(failure, 1);
      if (f !== undefined) return Promise.resolve(problem(f.status, f.message));
    }
    if (signedOut) return Promise.resolve(problem(403, 'Not signed in. Open the address shown in the setup window.'));
    return Promise.resolve(handle(input, method, text));
  };

  return {
    client: createWizardClient(fetchFn),
    fetch: fetchFn,
    knobs,
    calls,
    setDown: (d) => {
      down = d;
    },
    failNext: (path, status, message = '') => {
      failures.push({ path, status, message });
    },
    setSignedOut: (o) => {
      signedOut = o;
    },
    isFinished: () => finished,
    snapshot: view,
    everythingSent: () => sent.join('\n'),
  };
}
