// Sends every finished change on main to GitHub as its own pull request, and merges it there.
//   node release/github.mjs [--dry-run]
// Runs on the owner's computer, outside mandalia, with the sign-in of GitHub's program gh.
// It changes nothing in this folder's files or main. Exit code 2: GitHub or mandalia could not be
// reached, run it again later. Exit code 1: it stopped for a reason it names.
//   MANDALIA_NAME           the installation whose tickets are read (mandalia)
//   MANDALIA_GITHUB_REMOTE  another repository to talk to in place of GitHub's, for tests
//   MANDALIA_GITHUB_WAIT    milliseconds between two tries to merge (3000)
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { lock, ownKeys, secretIn, titled } from './common.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const repo = readFileSync(new URL('repository', import.meta.url), 'utf8').trim();
const remote = process.env.MANDALIA_GITHUB_REMOTE || `https://github.com/${repo}.git`;
const wait = Number(process.env.MANDALIA_GITHUB_WAIT ?? 3000);
const TRIES = 20;
const args = process.argv.slice(2);
const dry = args.includes('--dry-run');

class Stop extends Error {
  constructor(message, code = 1) {
    super(message);
    this.code = code;
  }
}
const firstLine = (text) => String(text).trim().split('\n')[0]?.slice(0, 300) ?? '';
const pause = () => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, wait);

function run(program, list, { input, env, binary } = {}) {
  const o = spawnSync(program, list, { input, env: { ...process.env, ...env }, maxBuffer: 2 ** 29, timeout: 300_000 });
  const stdout = o.stdout ?? Buffer.alloc(0);
  return {
    ok: o.status === 0,
    missing: o.error?.code === 'ENOENT',
    stdout: binary ? stdout : stdout.toString('utf8'),
    stderr: String(o.stderr ?? '') || String(o.error?.message ?? ''),
  };
}

// ---- git ------------------------------------------------------------------------------------

const GIT = ['-C', root, '-c', 'core.quotePath=false', '-c', 'core.hooksPath=/dev/null'];
// gh's sign-in, and no other that may be saved on this computer.
const SIGN_IN = ['-c', 'credential.helper=', '-c', 'credential.helper=!gh auth git-credential'];
const gitEnv = { GIT_TERMINAL_PROMPT: '0', GCM_INTERACTIVE: 'never', GIT_NO_REPLACE_OBJECTS: '1' };
const tryGit = (list, options) => run('git', [...GIT, ...list], { ...options, env: gitEnv });
function git(...list) {
  const o = tryGit(list);
  if (!o.ok) throw new Stop(`git ${list[0]} failed: ${firstLine(o.stderr)}`);
  return o.stdout.trim();
}
function talk(...list) {
  const o = tryGit([...SIGN_IN, ...list]);
  if (o.missing) throw new Stop('Git is missing.', 2);
  if (!o.ok) throw new Stop(`GitHub could not be reached (git ${list[0]}): ${firstLine(o.stderr)}`, 2);
  return o.stdout.trim();
}
const lines = (text) => text.split('\n').filter(Boolean);
const tree = (commit) => git('rev-parse', `${commit}^{tree}`);
const contains = (newer, older) => tryGit(['merge-base', '--is-ancestor', older, newer]).ok;
const short = (commit) => commit.slice(0, 8);

/** The branches on GitHub by name. */
function branches() {
  return new Map(lines(talk('ls-remote', '--heads', remote)).map((l) => l.split('\t')).map(([id, ref]) => [ref.replace('refs/heads/', ''), id]));
}

/** GitHub's main, brought here without moving anything of this folder. */
function theirMain() {
  const id = branches().get('main');
  if (!id) throw new Stop('GitHub has no main branch, so nothing was done.');
  talk('fetch', '-q', '--no-tags', '--no-write-fetch-head', '--no-recurse-submodules', remote, 'refs/heads/main');
  return id;
}

const baseOf = (theirs, ours) => tryGit(['merge-base', theirs, ours]).stdout.trim();

/** Stops when GitHub's main was changed by someone, as far as the commit about to go there knows. */
function unchanged(theirs, ours) {
  const base = baseOf(theirs, ours);
  if (!base) throw new Stop("GitHub's main shares no history with the main here, so nothing was done.");
  if (tree(base) !== tree(theirs)) throw new Stop('Someone changed files on GitHub, so nothing was done. Bring those changes into main here first.');
}

// ---- gh and mandalia -----------------------------------------------------------------------

const tryGh = (list, input) => run('gh', list, { input, env: { GH_PROMPT_DISABLED: '1' } });
function gh(list, input) {
  const o = tryGh(list, input);
  if (!o.ok) throw new Stop(`GitHub's program gh failed (${list.slice(0, 2).join(' ')}): ${firstLine(o.stderr)}`, 2);
  return o.stdout.trim();
}
const pulls = (branch) => JSON.parse(gh(['pr', 'list', '--repo', repo, '--head', branch, '--state', 'all', '--json', 'number,state,headRefOid,baseRefName']) || '[]');

function signedIn() {
  const o = tryGh(['auth', 'status', '--hostname', 'github.com']);
  if (o.missing) throw new Stop("GitHub's program gh is missing. Install it from https://cli.github.com, then run: gh auth login", 2);
  if (!o.ok) throw new Stop('You are not signed in to GitHub. Run: gh auth login', 2);
}

/** What the running mandalia answers, or null. */
function mandalia(...list) {
  const container = `${process.env.MANDALIA_NAME || 'mandalia'}-engine`;
  const o = run('docker', ['exec', container, 'mandalia', ...list, '--json']);
  try {
    return { answer: o.ok ? JSON.parse(o.stdout) : null, why: firstLine(o.stderr) };
  } catch {
    return { answer: null, why: firstLine(o.stderr) };
  }
}

const shown = new Map();
function ticket(key) {
  if (!shown.has(key)) {
    const { answer, why } = mandalia('ticket', 'show', key);
    if (!answer?.ticket) throw new Stop(`mandalia did not answer about ${key}. Is it running? ${why}`, 2);
    shown.set(key, answer);
  }
  return shown.get(key);
}

let keys;
/** The ticket a title names, as it is written there: mandalia's key now, or one it had. */
function ticketOf(title) {
  if (!/^[A-Z]+[0-9]*-\d+:/.test(title)) return undefined;
  if (!keys) {
    const { answer, why } = mandalia('status');
    const found = ownKeys(answer);
    if (!found.length) throw new Stop(`mandalia did not say which key its own product has. Is it running? ${why}`, 2);
    keys = found;
  }
  return titled(title, keys)?.name;
}

// ---- what a pull request says --------------------------------------------------------------

const oneLine = (text, most) => {
  const t = String(text).replace(/\s+/g, ' ').trim();
  return t.length > most ? `${t.slice(0, most - 1)}…` : t;
};

/** Whether a commit changes nothing but the copy of this library. */
function onlyCopy(commit, library) {
  const files = git('diff-tree', '-r', '-z', '--name-only', '--no-renames', '--no-commit-id', `${commit}^1`, commit).split('\0').filter(Boolean);
  // mandalia itself also keeps copies for what a new product starts with and for its pages.
  return files.length > 0 && files.every((f) => ['', 'template/', 'web/'].some((at) => f.startsWith(`${at}vendor/${library}/`)));
}

/** Whether a commit does nothing but give this library's package another release's address, in package.json
 *  and lock files. */
function onlyRaise(commit, library) {
  const files = git('diff-tree', '-r', '-z', '--name-only', '--no-renames', '--no-commit-id', `${commit}^1`, commit).split('\0').filter(Boolean);
  // What is left of such a file without all that says which version of the library it is.
  const rest = (at, file) => {
    const all = JSON.parse(git('show', `${at}:${file}`));
    for (const of of [all, all.packages?.[''] ?? {}]) {
      for (const kind of ['dependencies', 'devDependencies']) {
        if (/^https:\/\/github\.com\/[^/]+\/[^/]+\/releases\/download\/v/.test(of[kind]?.[library])) delete of[kind][library];
      }
    }
    const locked = all.packages?.[`node_modules/${library}`];
    if (locked) for (const field of ['version', 'resolved', 'integrity']) delete locked[field];
    return JSON.stringify(all);
  };
  try {
    return files.length > 0 && files.every((f) => /^(?:(?:web|template)\/)?package(-lock)?\.json$/.test(f) && rest(`${commit}^1`, f) === rest(commit, f));
  } catch {
    // A file that was added, removed or cannot be read is not a raise.
    return false;
  }
}

/** Whether a library's newer version went in on its checks alone, as it may: its own change was reviewed
 *  in the library. What counts is what came last before this very commit was merged. A review from
 *  before the ticket was started afresh says nothing about it, nor does one of later work. */
function copied(commit, library, finished) {
  if (!library || !(onlyCopy(commit, library) || onlyRaise(commit, library))) return false;
  const merge = finished.find((a) => a.kind === 'merge' && a.output_commit === commit);
  const last = finished.find((a) => (!merge || a.id < merge.id) && (a.kind === 'check' || a.kind === 'review') && (a.outcome === 'ok' || a.outcome === 'work'));
  return last?.kind === 'check' && last.outcome === 'ok';
}

/** For a ticket from a performance hunt, what its builder measured: this stands at the top. */
function hunted(measured) {
  if (!measured) return [];
  const rows = measured.conditions.map((c) => `- ${oneLine(c.condition, 100)}: ${c.after} ${oneLine(c.unit, 60)}, before ${c.before}`);
  return ['10WH (10x Win Hunt)', '', ...rows, `Risk left: ${measured.risk}. ${oneLine(measured.why_risk, 500)}`, ''];
}

/** What the ticket's attempts say, or why this commit may not be sent. Never comments, body or proof. */
function report(commit, key) {
  const { ticket: t, attempts = [], measured } = ticket(key);
  const finished = [...attempts].sort((a, b) => b.id - a.id).filter((a) => a.state === 'finished');
  const review = finished.find((a) => a.kind === 'review' && (a.outcome === 'ok' || a.outcome === 'work'));
  const copy = copied(commit, t.takes, finished);
  if (review?.outcome !== 'ok' && !copy) {
    throw new Stop(`${key} was not sent: ${review ? 'its last review was not good' : 'it has no review'} (commit ${short(commit)}).`);
  }
  let checks = [];
  if (finished.some((a) => a.kind === 'check' && a.outcome === 'ok')) {
    try {
      checks = JSON.parse(git('show', `${commit}:mandalia.json`)).checks.map((c) => c.name);
    } catch {
      checks = [];
    }
    if (!checks.length) checks = ["the ticket's own"];
  }
  const found = (review?.findings ?? []).map((f) => `- ${oneLine(f.claim, 200)}`);
  return [
    ...hunted(measured),
    oneLine(t.plain_summary || 'No summary was written.', 600),
    '',
    checks.length ? `Checks passed: ${checks.join(', ')}.` : 'Checks: no passed run is on record.',
    copy ? 'Only the version of a library moved; its change was reviewed there.' : found.length ? `The review passed, and noted:\n${found.slice(0, 8).join('\n')}` : 'The review passed and found nothing.',
  ].join('\n');
}

function describe(commit) {
  const key = ticketOf(commit.title);
  return key ? report(commit.id, key) : 'This change has no ticket (a new version, a change by the owner, or two lines of work joined), so there is no check or review to report.';
}

// ---- what a commit brings ------------------------------------------------------------------

function blob(id) {
  const o = tryGit(['cat-file', 'blob', id], { binary: true });
  if (!o.ok) throw new Stop(`git cat-file failed: ${firstLine(o.stderr)}`);
  // Zero bytes are dropped, so that text saved in two bytes a letter is read too.
  return o.stdout.toString('utf8').replaceAll('\0', '').split(/\r?\n/);
}

/** The files a commit brings against one parent: path -> [old blob, new blob]. */
function changed(parent, commit) {
  const range = parent ? [parent, commit] : ['--root', commit];
  const parts = git('diff-tree', '-r', '-z', '--no-renames', '--no-commit-id', ...range).split('\0').filter(Boolean);
  const files = new Map();
  for (let i = 0; i + 1 < parts.length; i += 2) {
    const [, mode, from, to] = parts[i].split(' ');
    if (mode !== '000000' && mode !== '160000') files.set(parts[i + 1], [from, to]);
  }
  return files;
}

/** Every finding in one commit, as [what, where]. */
function scanCommit(id) {
  const [parents, ...about] = git('show', '-s', '--no-show-signature', '--format=%P%x00%an <%ae>%x00%cn <%ce>%x00%B', id).split('\0');
  const found = [];
  const at = (what, where) => what && found.push([what, `${where}, commit ${short(id)}`]);
  at(secretIn(about.slice(0, 2).join('\n')), "the author's address");
  for (const line of about.slice(2).join('\0').split('\n')) at(secretIn(line), 'the message');

  // For a merge, only what none of its parents had: the rest is looked at where it was written.
  const against = parents ? parents.split(' ') : [null];
  const [first, ...others] = against.map((p) => changed(p, id));
  for (const [path, [from, to]] of first) {
    if (!others.every((o) => o.has(path))) continue;
    const froms = [from, ...others.map((o) => o.get(path)[0])].filter((b) => !/^0+$/.test(b));
    const had = new Set(froms.flatMap(blob));
    const named = secretIn(path);
    // A name that holds the value is not repeated.
    const where = named ? 'a file name' : path;
    // A name no parent had is new.
    if (!froms.length) at(named, where);
    let inTest = /(^|\/)tests?\//.test(path) || /\.test\.\w+$/.test(path);
    for (const line of blob(to)) {
      if (path.endsWith('.rs') && line.startsWith('#[cfg(test)]')) inTest = true;
      if (!had.has(line)) at(secretIn(line, path, inTest), where);
    }
  }
  return found;
}

function scan(ours, theirs, planned) {
  const found = lines(git('rev-list', '--reverse', ours, `^${theirs}`)).flatMap(scanCommit);
  for (const { commit, title, text } of planned) {
    for (const line of [title, ...text.split('\n')]) {
      const what = secretIn(line);
      if (what) found.push([what, `the pull request text of commit ${short(commit)}`]);
    }
  }
  if (found.length) {
    const [what, where] = found[0];
    const more = new Set(found.map((f) => f.join())).size - 1;
    throw new Stop(`Nothing was sent: there is ${what} in ${where}${more ? ` (and ${more} more)` : ''}.`);
  }
}

// ---- sending -------------------------------------------------------------------------------

/** One entry a pull request, oldest first, and why the walk ended early, if it did. */
function plan(ours, theirs) {
  const commits = lines(git('rev-list', '--first-parent', '--reverse', ours, `^${theirs}`)).map((id) => ({ id, title: git('show', '-s', '--no-show-signature', '--format=%s', id) }));
  const planned = [];
  let along = [];
  for (const commit of commits) {
    // GitHub's main may hold joined work that older commits here lack. Merged alone, they would
    // not give their own files, so they go along with the first one that has it.
    const base = baseOf(theirs, commit.id);
    if (!base || tree(base) !== tree(theirs)) {
      along.push(commit);
      continue;
    }
    try {
      const parts = [...along, commit].map((c) => (along.length ? `${c.title}\n${describe(c)}` : describe(c)));
      planned.push({ commit: commit.id, title: commit.title, text: parts.join('\n\n') });
    } catch (error) {
      if (error.code !== 1) throw error;
      return { planned, stopped: error };
    }
    along = [];
  }
  return { planned };
}

function branchName({ commit, title }, heads) {
  const key = ticketOf(title);
  const version = /^Version (\d+\.\d+\.\d+)$/.exec(title)?.[1];
  const name = key ? key.toLowerCase() : version ? `version-${version}` : `change-${short(commit)}`;
  const earlier = pulls(name);
  const own = heads.get(name) === commit || (!heads.has(name) && earlier.some((p) => p.headRefOid === commit));
  const taken = heads.has(name) || earlier.some((p) => p.headRefOid !== commit);
  return own || !taken ? name : `${name}-${short(commit)}`;
}

function drop(branch) {
  talk('push', '-q', remote, `:refs/heads/${branch}`);
}

/** Branches of merged pull requests that a broken off run left behind. */
function tidy(ours, theirs) {
  const sent = new Set(lines(git('rev-list', '--first-parent', ours)));
  for (const [name, id] of branches()) {
    const plain = name.replace(/-[0-9a-f]{8}$/, '');
    if (!sent.has(id) || !contains(theirs, id)) continue;
    if (!/^(version-\d+\.\d+\.\d+|change)$/.test(plain) && !(plain === plain.toLowerCase() && ticketOf(`${plain.toUpperCase()}:`))) continue;
    if (!pulls(name).some((p) => p.state === 'MERGED' && p.headRefOid === id)) continue;
    if (!dry) drop(name);
    console.log(`${dry ? 'Would delete' : 'Deleted'} the left-over branch ${name}.`);
  }
}

function merge(number, commit) {
  let why = '';
  for (let i = 0; i < TRIES; i++) {
    const o = tryGh(['pr', 'merge', String(number), '--repo', repo, '--merge', '--match-head-commit', commit]);
    if (o.ok) return;
    why = firstLine(o.stderr);
    if (JSON.parse(gh(['pr', 'view', String(number), '--repo', repo, '--json', 'state'])).state === 'MERGED') return;
    pause();
  }
  throw new Stop(`GitHub did not merge pull request ${number}: ${why}`);
}

function send(change) {
  const { commit, title, text } = change;
  unchanged(theirMain(), commit);
  const heads = branches();
  const branch = branchName(change, heads);
  // Nobody is to be told by name: an @ in a review's words would do that.
  const body = text.replace(/(^|[^\w.])@(?=\w)/g, '$1@\u200b');
  if (dry) {
    console.log(`Would send ${short(commit)} as the branch ${branch}:\n  ${title}\n${body.replace(/^/gm, '    ')}`);
    return;
  }
  if (heads.get(branch) !== commit) talk('push', '-q', remote, `${commit}:refs/heads/${branch}`);
  const open = () => pulls(branch).find((p) => p.state === 'OPEN' && p.headRefOid === commit && p.baseRefName === 'main');
  let pull = open();
  if (!pull) {
    gh(['pr', 'create', '--repo', repo, '--base', 'main', '--head', branch, '--title', title, '--body-file', '-'], body);
    for (let i = 0; !(pull = open()) && i < TRIES; i++) pause();
    if (!pull) throw new Stop(`GitHub does not show the pull request for ${branch} yet.`, 2);
  }
  merge(pull.number, commit);
  let theirs = theirMain();
  for (let i = 0; !contains(theirs, commit) && i < TRIES; i++) {
    pause();
    theirs = theirMain();
  }
  if (!contains(theirs, commit) || tree(theirs) !== tree(commit)) {
    throw new Stop(`After pull request ${pull.number}, GitHub's files are not those of commit ${short(commit)}. Nothing more was sent.`);
  }
  if (branches().get(branch) === commit) drop(branch);
  console.log(`Sent ${short(commit)} as pull request ${pull.number}: ${title}`);
}

function main() {
  if (args.some((a) => a !== '--dry-run')) throw new Stop('Use: node release/github.mjs [--dry-run]');
  const name = `mandalia-github-${createHash('sha256').update(root).digest('hex').slice(0, 12)}.`;
  lock(tmpdir(), name, new Stop('Another run is sending to GitHub right now. This one does nothing.'));
  const ours = git('rev-parse', '--verify', 'refs/heads/main');
  // First without a sign-in, so that a missing network is not called a missing sign-in.
  const theirs = theirMain();
  signedIn();
  unchanged(theirs, ours);
  const { planned, stopped } = plan(ours, theirs);
  scan(ours, theirs, planned);
  tidy(ours, theirs);
  for (const change of planned) send(change);
  if (stopped) throw stopped;
  if (!planned.length) console.log('GitHub has everything that is on main.');
}

try {
  main();
} catch (error) {
  console.error(error instanceof Stop ? error.message : `It stopped: ${firstLine(error.message)}`);
  process.exitCode = error.code === 2 ? 2 : 1;
}
