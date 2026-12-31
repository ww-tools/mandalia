// Releases mandalia by itself when its changes are ready, with the owner's standing yes to publishing.
//   node release/auto.mjs [--dry-run] [--again]
// Runs on the owner's computer, outside mandalia, with MANDALIA_KEY (the private key) and the sign-in
// of GitHub's program gh. One run looks, and releases when it is time: it checks and builds in a copy
// of main, installs, sends the code to GitHub and publishes. Its lock, record and log (the last 30
// runs) are in ~/.mandalia-release/. Exit code 2: try again later. Exit code 1: it stopped for a
// reason it names.
//   MANDALIA_GITHUB_REMOTE  another repository to talk to in place of GitHub's, for tests
//   MANDALIA_RELEASE_PORT   the port mandalia answers on (7700)
//   MANDALIA_RELEASE_WAIT   milliseconds the new version has to come up (600000)
//   MANDALIA_RELEASE_STEP_LIMIT  milliseconds the check and build, and the installation, may each take
//                                (14400000), for tests
import { createPrivateKey, createPublicKey } from 'node:crypto';
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { homes, lock, ownKeys, secretIn, titled, within } from './common.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const repo = readFileSync(new URL('repository', import.meta.url), 'utf8').trim();
const home = join(homedir(), '.mandalia-release');
const copy = join(home, 'copy');
const recordFile = join(home, 'record.json');
const logFile = join(home, 'log');
// Where mandalia is installed, and where its two files are kept while a new version is tried. .env
// holds the database password, so the copy is for the owner only and goes when the release ends.
const installed = join(homedir(), '.mandalia');
const kept = join(home, 'before');
const FILES = ['.env', 'compose.yaml'];
// What compose.yaml is filled in with. Compose takes the shell's before .env's (see install.sh).
const FILLED_IN = ['NAME', 'PORT', 'PRODUCTS', 'DB_PASSWORD', 'ENGINE_IMAGE', 'STEP_IMAGE', 'DB_IMAGE', 'RELEASES', 'MANDALIA_FOLDER'];
const port = Number(process.env.MANDALIA_RELEASE_PORT || 7700);
const limit = Number(process.env.MANDALIA_RELEASE_WAIT || 600_000);
const stepLimit = Number(process.env.MANDALIA_RELEASE_STEP_LIMIT || 4 * 3_600_000);
const args = process.argv.slice(2);
const dry = args.includes('--dry-run');
const HOURS = 20;
const HELD_HOURS = 48;
const FAILURES = 3;
const TICKET = 'Fix the failed release';
// An open ticket filed under the earlier name is still the one.
const EARLIER = 'A release could not be made';
const HOUR = 3_600_000;

class Stop extends Error {
  constructor(message, code = 1) {
    super(message);
    this.code = code;
  }
}

// What the programs started here get. The key goes to publishing only, and nothing set in the
// owner's shell changes what is built or how it is installed.
const keyFile = process.env.MANDALIA_KEY ? resolve(process.env.MANDALIA_KEY) : '';
const clean = { ...process.env };
for (const name of ['MANDALIA_KEY', 'MANDALIA_NAME', 'NOTES', 'RELEASES_AT', 'NAME', 'PORT', 'PRODUCTS', 'YES', 'NO_OPEN']) delete clean[name];

// ---- the log and the record ----------------------------------------------------------------

let earlier;
const entry = [`== ${new Date().toISOString()}${args.length ? ` ${args.join(' ')}` : ''}`];
let logging = false;

function say(text) {
  console.log(text);
  entry.push(text);
  if (!logging) return;
  earlier ??= (existsSync(logFile) ? readFileSync(logFile, 'utf8') : '').split(/^(?=== )/m).filter(Boolean).slice(-29).join('');
  writeFileSync(logFile, `${earlier}${entry.join('\n')}\n`);
}

let record = { failures: 0 };
function save() {
  if (dry) return;
  writeFileSync(`${recordFile}.new`, `${JSON.stringify(record, null, 2)}\n`);
  renameSync(`${recordFile}.new`, recordFile);
}

// ---- other programs ------------------------------------------------------------------------

/** Runs a program within its time. When that is over, `late` says so, naming the step. */
function timed(program, list, { step, timeout, ...options }) {
  const o = within(timeout, program, list, options);
  if (!o.late) return { ...o, late: '' };
  const time = timeout < 60_000 ? `${timeout / 1000} seconds` : `${Math.round(timeout / 60_000)} minutes`;
  const late = `Out of time: ${step} did not end within ${time}, so it was ended with everything it had started.`;
  say(late);
  return { ...o, status: null, late };
}

function run(program, list, { cwd = root, env = clean, timeout = 300_000, step = `${program} ${list[0]}` } = {}) {
  const o = timed(program, list, { step, timeout, cwd, env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  const stderr = o.late ? `${o.stderr}\n${o.late}` : o.stderr || String(o.error?.message ?? '');
  return { ok: o.status === 0, code: o.status, stdout: o.stdout ?? '', stderr };
}

/** A long run whose output goes to a file, so that none is too much. */
function long(program, list, { step, cwd, env = clean }) {
  const file = join(home, 'step.log');
  const out = openSync(file, 'w');
  const o = timed(program, list, { step, timeout: stepLimit, cwd, env, stdio: ['ignore', out, out] });
  closeSync(out);
  const output = [readFileSync(file, 'utf8'), o.error?.message, o.late].filter(Boolean).join('\n');
  return { ok: o.status === 0, late: !!o.late, output };
}

const lastLine = (text) => scrub(String(text).trim().split('\n').at(-1) ?? '').slice(0, 300);

function tryGit(list, cwd = root) {
  return run('git', ['-C', cwd, '-c', 'core.quotePath=false', ...list], { step: `git ${list[0]}` });
}
function git(list, cwd = root) {
  const o = tryGit(list, cwd);
  if (!o.ok) throw new Stop(`git ${list[0]} failed: ${lastLine(o.stderr)}`);
  return o.stdout.trim();
}
const contains = (newer, older) => tryGit(['merge-base', '--is-ancestor', older, newer]).ok;

function mandalia(...list) {
  const o = run('docker', ['exec', 'mandalia-engine', 'mandalia', ...list], { step: `asking mandalia (${list[0]})` });
  if (!o.ok) throw new Stop(`mandalia did not answer. Is it running? ${lastLine(o.stderr)}`, 2);
  return o.stdout;
}
function ask(...list) {
  const text = mandalia(...list, '--json');
  try {
    return JSON.parse(text);
  } catch {
    throw new Stop('mandalia gave an answer that could not be read.', 2);
  }
}
let keys;
/** The key of mandalia's own product, and those it had. */
function keyNames() {
  if (!keys) {
    const found = ownKeys(ask('status'));
    if (!found.length) throw new Stop('mandalia has no product of its own, so there is nothing to release for.', 2);
    keys = found;
  }
  return keys;
}
const openTickets = () => ask('ticket', 'list', '--product', keyNames()[0], '--status', 'backlog,todo,in_progress,in_review,needs_you');

// ---- what must not be shown ----------------------------------------------------------------

/** The database passwords that were read, to be left out of everything that is shown. */
const passwords = new Set();
function hide(env) {
  const password = /^DB_PASSWORD[=](.+?)\r?$/m.exec(env ?? '')?.[1];
  if (password) passwords.add(password);
}

/** Text of a program's output, without the user folder and without anything secret. */
function scrub(text) {
  let t = String(text)
    .replace(/\x1b\[[0-9;]*[A-Za-z]/g, '')
    .replace(/-----BEGIN [A-Z0-9 ]*PRIVATE KEY[\s\S]*?(-----END [A-Z0-9 ]*-----|$)/g, '(a key was left out)');
  // Longest first, and as Windows writes it too.
  const folders = [...new Set([homedir(), ...homes].flatMap((h) => [h, h.replaceAll('/', '\\'), h.replaceAll('\\', '/')]))].sort((a, b) => b.length - a.length);
  for (const folder of folders.filter((f) => f.length > 3)) {
    t = t.replace(new RegExp(`${folder.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\w-])`, 'gi'), '~');
  }
  for (const password of passwords) t = t.replaceAll(password, '(left out)');
  return t.split(/\r?\n|\r/).map((line) => (secretIn(line) ? '(a line with a secret or personal data was left out)' : line)).join('\n');
}

/** The last lines, and before them what failed earlier: checks run side by side, so that is often far up. */
function tail(output) {
  const text = scrub(output).split('\n').filter((l) => l.trim()).map((l) => l.slice(0, 300)).join('\n');
  const last = text.split('\n').slice(-40).join('\n').slice(-3000);
  // Each failure with what follows it: a whole stage prints its output unindented.
  const failed = text.slice(0, -last.length).match(/^FAIL .*(\n(?!(ok|FAIL) ).*){0,12}/gm)?.map((f) => f.slice(0, 500)).join('\n').slice(0, 3000);
  return failed ? `${failed}\n[…]\n${last}` : last;
}

// ---- the key -------------------------------------------------------------------------------

/** Why no release can be signed, or nothing. Never says where the key is or what is in it. */
function keyTrouble() {
  if (!keyFile) return 'No release: MANDALIA_KEY is not set.';
  if (!existsSync(keyFile)) return 'No release: there is no key file where MANDALIA_KEY says.';
  let mine;
  try {
    mine = createPublicKey(createPrivateKey(readFileSync(keyFile))).export({ type: 'spki', format: 'der' }).toString('base64');
  } catch {
    return 'No release: the file MANDALIA_KEY names is not a key.';
  }
  const trusted = tryGit(['show', 'refs/heads/main:crates/engine/release-key.pub']).stdout.trim();
  if (!trusted) return 'No release: crates/engine/release-key.pub is empty, so nobody could update with it.';
  return mine === trusted ? null : 'No release: the key in MANDALIA_KEY does not fit crates/engine/release-key.pub.';
}

// ---- GitHub --------------------------------------------------------------------------------

const numbers = (v) => v.split('.').map(Number);
const compare = (a, b) => numbers(a).reduce((r, n, i) => r || n - numbers(b)[i], 0);

/** The versions published on GitHub, the newest first. */
function published() {
  const o = run('gh', ['release', 'list', '--repo', repo, '--limit', '100', '--json', 'tagName,isDraft,publishedAt'], { env: { ...clean, GH_PROMPT_DISABLED: '1' } });
  if (!o.ok) throw new Stop(`GitHub's releases could not be read: ${lastLine(o.stderr)}`, 2);
  return JSON.parse(o.stdout || '[]')
    .map((r) => ({ version: /^v(\d+\.\d+\.\d+)$/.exec(r.tagName)?.[1], at: Date.parse(r.publishedAt), draft: r.isDraft }))
    .filter((r) => r.version && !r.draft)
    .sort((a, b) => compare(b.version, a.version));
}

function send() {
  const o = run(process.execPath, [join(root, 'release', 'github.mjs'), ...(dry ? ['--dry-run'] : [])], { step: 'sending the code to GitHub', timeout: HOUR });
  for (const line of o.stdout.split('\n').filter(Boolean)) say(line);
  if (!o.ok) throw new Stop(lastLine(o.stderr), o.code === 2 ? 2 : 1);
}

// ---- deciding ------------------------------------------------------------------------------

/** The commit a published version was made from, when it is known here. */
function commitOf(version) {
  const own = git(['log', '--format=%H %s', 'refs/heads/main']).split('\n').find((l) => l.slice(41) === `Version ${version}`);
  if (own) return own.slice(0, 40);
  const tag = run('gh', ['api', `repos/${repo}/commits/v${version}`, '--jq', '.sha']);
  const id = tag.stdout.trim();
  return tag.ok && /^[0-9a-f]{40}$/.test(id) && contains('refs/heads/main', id) ? id : null;
}

const GIVEN = /^(roles|plugin|template|images|install)\//;
const OWN = /^(tests|web\/tests|docs|release|tools)\/|^(check|cargo\.sh)$|(^|\/)(CLAUDE\.md|\.git(ignore|attributes|modules|keep))$/;
/** Whether a change to this file changes something a person gets. */
const noticed = (file) => GIVEN.test(file) || !OWN.test(file);

/** The tickets finished since a commit: the keys of all of them, and those that change something a
 *  person gets. */
function news(since, base) {
  const all = new Set();
  const keys = new Set();
  const range = since ? [base, `^${since}`] : [base];
  for (const line of git(['log', '--first-parent', '--reverse', '--format=%H%x09%P%x09%s', ...range]).split('\n').filter(Boolean)) {
    const [id, parents, ...title] = line.split('\t');
    // Under the key it has now, as mandalia names it in what waits for what.
    const found = titled(title.join('\t'), keyNames());
    if (!found) continue;
    const key = `${keyNames()[0]}-${found.number}`;
    all.add(key);
    const [first] = parents.split(' ');
    const files = git(['diff-tree', '-r', '-z', '--name-only', '--no-renames', '--no-commit-id', ...(first ? [first, id] : ['--root', id])]).split('\0').filter(Boolean);
    if (files.some(noticed)) keys.add(key);
  }
  return { all, tickets: [...keys].map((key) => ask('ticket', 'show', key).ticket) };
}

/** The keys of the tickets that are being built, or about to be. An epic is never
 *  built itself and stays open as long as a ticket inside does, so only those inside are looked at. */
function busy(open) {
  const byKey = new Map(open.map((t) => [t.key, t]));
  // Whether it waits, also through others, for one that was set aside or needs the owner. An epic
  // that is waited for is not finished while such a one is inside it.
  const stuck = (t, seen = new Set()) => (t.waits_for ?? []).some((key) => aside(byKey.get(key), seen));
  const aside = (t, seen) => {
    if (!t || seen.has(t.key)) return false;
    seen.add(t.key);
    if (t.status === 'backlog' || t.status === 'needs_you' || stuck(t, seen)) return true;
    return t.type === 'epic' && open.some((inside) => inside.parent_id === t.id && aside(inside, seen));
  };
  const coming = (t) => t.status === 'in_progress' || t.status === 'in_review' || (t.status === 'todo' && !stuck(t));
  return open.filter((t) => t.type !== 'epic' && coming(t)).map((t) => t.key);
}

/** Those of the keys whose ticket waits, directly or through others, for one that is finished and not
 *  released. A ticket in the list names only unfinished ones, so each is looked up. Who waits for an
 *  epic waits for every ticket inside it. */
function onUnreleased(keys, unreleased) {
  const shown = new Map();
  const next = (key) => {
    if (!shown.has(key)) {
      const { ticket, links = [], children = [] } = ask('ticket', 'show', key);
      const waits = ticket.status === 'done' ? [] : links.filter((l) => l.kind === 'depends_on' && l.outgoing);
      shown.set(key, [...waits, ...(ticket.type === 'epic' ? children : [])].map((other) => other.key));
    }
    return shown.get(key);
  };
  const reaches = (key, seen) => next(key).some((other) => {
    if (unreleased.has(other)) return true;
    if (seen.has(other)) return false;
    seen.add(other);
    return reaches(other, seen);
  });
  return keys.filter((key) => reaches(key, new Set([key])));
}

const named = (keys) => `${keys.slice(0, 5).join(', ')}${keys.length > 5 ? ' and more' : ''}`;

const repair = (t) => t.type === 'bug' || (t.labels ?? []).includes('found-while-building');

/** What people read about a version: the first sentence of each summary, what is new first. */
function notesOf(tickets) {
  const keyed = new RegExp(`\\s*\\(?\\b(${keyNames().join('|')})-\\d+\\b\\)?:?`, 'g');
  const lines = [...tickets]
    .sort((a, b) => Number(repair(a)) - Number(repair(b)))
    .map((t) => {
      const text = String(t.plain_summary ?? '').replace(keyed, '').replace(/\s+/g, ' ').trim();
      // The look is at the whole summary, since a cut could hide half of what it looks for.
      if (!text || secretIn(text)) return '';
      let first = text.split(/(?<=[.!?]) (?=\p{Lu})/u)[0];
      if (first.length > 200) first = `${first.slice(0, 200).replace(/\s+\S*$/, '')}…`;
      // Nobody is to be told by name: an @ would do that.
      return first.replace(/(^|[^\w.])@(?=\w)/g, '$1');
    })
    .filter(Boolean);
  const all = [...new Set(lines)];
  if (!all.length) return 'Small improvements and repairs.';
  return [...all.slice(0, 6).map((l) => `- ${l}`), ...(all.length > 6 ? ['- And more small changes.'] : [])].join('\n');
}

/** Why not now, or what to release. */
function decide(base) {
  const newest = published()[0];
  const { all, tickets } = news(newest ? commitOf(newest.version) : null, base);
  if (!tickets.length) return { wait: `nothing a person would notice is new${newest ? ` since version ${newest.version}` : ''}.` };
  const coming = busy(openTickets());
  const holding = onUnreleased(coming, all);
  const urgent = tickets.some((t) => repair(t) && t.priority === 'highest');
  const age = newest ? Date.now() - newest.at : 0;
  if (holding.length && !urgent && age < HELD_HOURS * HOUR) {
    return { wait: `waiting for ${named(holding)}, which ${holding.length === 1 ? 'goes' : 'go'} on from finished work that is not released yet. It waits until ${HELD_HOURS} hours after the last release at most.` };
  }
  if (newest && !urgent && age < HOURS * HOUR) return { wait: `the last one is less than ${HOURS} hours old.` };
  let rest = 'no work is going on';
  if (holding.length) {
    rest = urgent
      ? `an urgent repair does not wait for ${named(holding)}`
      : `the last release is more than ${HELD_HOURS} hours old, so it no longer waits for ${named(holding)}`;
  } else if (coming.length) {
    rest = `it does not wait for ${named(coming)}: no finished, unreleased work is needed there`;
  }
  const why = `${tickets.map((t) => t.key).join(', ')} ${tickets.length === 1 ? 'is' : 'are'} new${urgent ? ', with an urgent repair' : ''}, and ${rest}.`;
  return { kind: tickets.every(repair) ? 'repair' : 'new', notes: notesOf(tickets), why, finished: [...all] };
}

// ---- making it -----------------------------------------------------------------------------

/** Files the ticket about a failed release, unless one is open. Kept for the next run if it cannot. */
function report() {
  if (!record.report) return;
  try {
    if (!openTickets().some((t) => [TICKET, EARLIER].includes(t.title))) {
      mandalia('ticket', 'add', '--product', keyNames()[0], '--title', TICKET, '--body', record.report, '--type', 'bug', '--priority', 'highest');
      say(`A ticket about it was added to ${keyNames()[0]}.`);
    }
    delete record.report;
    save();
  } catch (error) {
    if (!(error instanceof Stop)) throw error;
    say('The ticket about it could not be added yet. The next run tries again.');
  }
}

/** Removes the copy, trying for a short while, as an ended program may not have let go of it yet.
 *  When it stays, that is said and nothing is thrown, so that what failed before is still told. */
function removeCopy() {
  for (let tries = 1; ; tries++) {
    try {
      rmSync(copy, { recursive: true, force: true });
      return true;
    } catch (error) {
      if (tries === 5) {
        say(`The folder ~/.mandalia-release/copy could not be removed (${error.code}). A program is probably still using it: end that program or restart the computer.`);
        return false;
      }
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1000);
    }
  }
}

/** A check, build or installation that did not work: nothing is published. */
function failed(what, base, output, after = '', keepBuild = false) {
  const lines = tail(output);
  record.failures += 1;
  record.tried = base;
  delete record.pending;
  record.report = `${what}, with main at ${base.slice(0, 8)}. Nothing was published.${after && ` ${after}`} The last lines it printed:\n\n${lines}`;
  save();
  forget();
  say(lines);
  if (after) say(after);
  report();
  if (!keepBuild) removeCopy();
  const stopped = record.failures >= FAILURES ? ` That is ${FAILURES} in a row, so it stops until you run it with --again.` : '';
  throw new Stop(`${what}. Nothing was published.${stopped}`);
}

/** mandalia's answer to a page visit at one of its addresses, or null when there is none. */
function visit(host, path, cookie) {
  return new Promise((done) => {
    const headers = { host: `${host}:${port}`, accept: 'text/html', 'sec-fetch-mode': 'navigate', ...(cookie && { cookie }) };
    const r = request({ host: '127.0.0.1', port, path, headers, timeout: 5000 }, (answer) => {
      answer.resume();
      done({ status: answer.statusCode, to: answer.headers.location ?? '', cookie: answer.headers['set-cookie']?.[0].split(';')[0] });
    });
    r.on('timeout', () => r.destroy());
    r.on('error', () => done(null));
    r.on('close', () => done(null));
    r.end();
  });
}

/** Gets in as the person does, with a link that works once. The cookie it gives, kept here only. */
async function letIn() {
  try {
    const link = new URL(mandalia('open').trim());
    return (await visit('localhost', link.pathname + link.search))?.cookie;
  } catch (error) {
    if (!(error instanceof Stop) && !(error instanceof TypeError)) throw error;
    return undefined;
  }
}

/** Whether a product's page opens. A version that asks for a pass answers for the product until it
 *  has one, so what counts then is the answer with it. */
async function opens(slug, session) {
  const host = `${slug}.localhost`;
  const asks = `http://localhost:${port}/pass?`;
  let answer = await visit(host, '/');
  if (answer?.to.startsWith(asks)) {
    const code = await visit('localhost', answer.to.slice(asks.length - '/pass?'.length), await session());
    const door = `http://${host}:${port}/`;
    if (!code?.to.startsWith(door)) return false;
    const pass = (await visit(host, code.to.slice(door.length - 1)))?.cookie;
    if (!pass) return false;
    answer = await visit(host, '/', pass);
    if (answer?.to.startsWith(asks)) return false;
  }
  return Boolean(answer) && answer.status < 500;
}

/** The products that are running and whose page opens. */
async function opening(slugs) {
  let asked;
  const session = () => (asked ??= letIn());
  const open = await Promise.all(slugs.map((slug) => opens(slug, session)));
  return slugs.filter((_, i) => open[i]);
}

/** Checks and builds the version in a copy of main. */
function build(base, decision) {
  if (!removeCopy()) throw new Stop('No release can be built while that folder is there. The next run tries again.', 2);
  git(['clone', '-q', '--no-checkout', '-c', 'core.autocrlf=false', root, copy]);
  git(['checkout', '-q', '-B', 'main', base], copy);
  for (const name of ['user.name', 'user.email']) {
    const value = tryGit(['config', name]).stdout.trim();
    if (value) git(['config', name, value], copy);
  }
  const next = run(process.execPath, [join(copy, 'release', 'version.mjs'), 'next', decision.kind, ask('status').version], { cwd: copy });
  if (!next.ok) throw new Stop(lastLine(next.stderr));
  const version = next.stdout.trim();
  const notes = join(home, 'notes.txt');
  writeFileSync(notes, `${decision.notes}\n`);
  say(`Checking and building version ${version}. This takes a while.`);
  const o = long('sh', ['release/update.sh', version, notes.replaceAll('\\', '/')], { step: `the check and build of version ${version}`, cwd: copy });
  if (!o.ok) failed(`The check or build of version ${version} ${o.late ? 'ran out of time' : 'failed'}`, base, o.output);
  record.pending = { version, base, commit: git(['rev-parse', 'HEAD'], copy), finished: decision.finished };
  save();
}

const distOf = (version) => join(copy, 'dist', `mandalia-${version}`);

// ---- the version before --------------------------------------------------------------------

const filesIn = (folder) => FILES.map((name) => (existsSync(join(folder, name)) ? readFileSync(join(folder, name)) : null));
const engineOf = (env) => /^ENGINE_IMAGE=(.*?)\r?$/m.exec(env ?? '')?.[1];
const forget = () => rmSync(kept, { recursive: true, force: true });

/** Each file is replaced whole, so that a run broken off leaves no half of one. */
function put(folder, contents) {
  contents.forEach((content, i) => {
    if (content === null) return;
    const file = join(folder, FILES[i]);
    rmSync(`${file}.new`, { force: true });
    writeFileSync(`${file}.new`, content, { mode: FILES[i] === '.env' ? 0o600 : 0o644 });
    renameSync(`${file}.new`, file);
  });
}

/** Copies what is installed. The version it is of, or null when nothing is installed here. */
function keep(version) {
  forget();
  const files = filesIn(installed);
  if (!files[0]) return null;
  mkdirSync(kept, { mode: 0o700 });
  put(kept, files);
  return version;
}

/** The new version's two files, for when what is installed is no longer them: the installer puts the
 *  old ones back itself when the new version is slow to answer. Its start file lies in the download,
 *  and .env is the one before with what the installers take from release.json. */
function filesOfNew(dist, release, old) {
  const values = { ENGINE_IMAGE: release.engine, STEP_IMAGE: release.step, DB_IMAGE: release.db, RELEASES: release.releases };
  // Byte for byte, apart from those values.
  let env = old.toString('latin1');
  for (const [name, value] of Object.entries(values)) {
    if (value) env = env.replace(new RegExp(`^${name}=.*`, 'm'), () => `${name}=${value}`);
  }
  return [Buffer.from(env, 'latin1'), readFileSync(join(dist, FILES[1]))];
}

/** Looks again and again until there is no trouble or the time is over. The last trouble. */
async function waitFor(time, look) {
  const end = Date.now() + time;
  for (;;) {
    const trouble = await look();
    if (!trouble || Date.now() >= end) return trouble;
    await new Promise((next) => setTimeout(next, Math.min(2000, limit / 10)));
  }
}

/** The products that stay closed. One the person stopped or removed meanwhile does not count. */
async function closedOf(products, now) {
  const open = await opening(products);
  return products.filter((slug) => {
    const state = now.products.find((p) => p.slug === slug)?.run_state;
    return state !== undefined && state !== 'stopped' && (state !== 'running' || !open.includes(slug));
  });
}

function answers(version) {
  try {
    return ask('status').version === version;
  } catch (error) {
    if (!(error instanceof Stop)) throw error;
    return false;
  }
}

/** The products closed once a version that answers has had time to open them. */
async function closedAfter(time, products) {
  let closed = products;
  await waitFor(time, async () => {
    try {
      closed = await closedOf(products, ask('status'));
    } catch (error) {
      if (!(error instanceof Stop)) throw error;
      closed = products;
    }
    return closed.length;
  });
  return closed;
}

/** Starts what the files in ~/.mandalia say, from the images that are here only. The products that stay closed, or null when that
 *  version does not answer. What Compose prints is not shown: it can hold the password. */
async function start(version, products) {
  const env = Object.fromEntries(Object.entries(clean).filter(([name]) => !FILLED_IN.includes(name.toUpperCase())));
  run('docker', ['compose', '-f', join(installed, FILES[1]), '--env-file', join(installed, FILES[0]), 'up', '-d', '--pull', 'never'], { step: `starting version ${version}`, env, timeout: HOUR / 6 });
  const time = Math.min(120_000, limit);
  if (await waitFor(time, () => !answers(version))) return null;
  return closedAfter(time, products);
}

/** Puts the version before back after one that did not come up, and says what became of it. */
async function goBack() {
  const { version, before, products } = record.pending;
  const [old, now] = [before ? filesIn(kept) : [null, null], filesIn(installed)];
  hide(old[0]);
  hide(now[0]);
  const release = JSON.parse(readFileSync(join(distOf(version), 'release.json'), 'utf8'));
  const { engine } = release;
  if (!old[0] || engineOf(old[0]) === engine) return { after: `There is no version before to go back to, so nothing was put back.` };

  const back = (how, closed) => ({
    after: `The version before, ${before}, ${how}. ${closed.length ? `These products stay closed: ${closed.join(', ')}. So the new version may not be the cause.` : 'All products open again.'}`,
  });
  const unchanged = old.every((file, i) => (file === null ? now[i] === null : now[i]?.equals(file)));
  if (unchanged && answers(before)) return back('still runs, so nothing had to be put back', await closedAfter(Math.min(120_000, limit), products));

  say(`Putting version ${before} back.`);
  put(installed, old);
  let closed = await start(before, products);
  if (closed) return back('was put back', closed);

  // It does not start, for one when the new version has changed the database. A mandalia with a
  // closed product is better than none.
  say(`Version ${before} does not start. Starting version ${version} again.`);
  put(installed, engineOf(now[0]) === engine ? now : filesOfNew(distOf(version), release, old[0]));
  closed = await start(version, products);
  if (closed) {
    return { after: `The version before, ${before}, did not start, so the new one, ${version}, stays. ${closed.length ? `These products are closed: ${closed.join(', ')}.` : 'All products open.'}` };
  }
  const installer = process.platform === 'win32' ? 'install.ps1' : 'install.sh';
  return {
    after: `Neither version ${before} nor version ${version} starts: mandalia is not running. Run the installer of version ${version} again: ~/.mandalia-release/copy/dist/mandalia-${version}/${installer}`,
    keepBuild: true,
  };
}

async function install() {
  const { version, base } = record.pending;
  // Kept, so that a run broken off in the middle still knows what ran before. Only once: after the
  // installer has run, what is installed may already be the new version.
  if (record.pending.products === undefined || record.pending.before === undefined) {
    const state = ask('status');
    record.pending.products ??= await opening(state.products.filter((p) => p.run_state === 'running').map((p) => p.slug));
    if (record.pending.before === undefined) record.pending.before = keep(state.version);
    save();
  }
  say(`Installing version ${version}.`);
  const dist = distOf(version).replaceAll('\\', '/');
  const step = `the installation of version ${version}`;
  const o = process.platform === 'win32'
    ? long('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', `${dist}/install.ps1`, '-Yes', '-NoOpen'], { step, cwd: home })
    : long('sh', [`${dist}/install.sh`], { step, cwd: home, env: { ...clean, YES: '1', NO_OPEN: '1' } });
  const undo = async (what, output) => {
    const { after, keepBuild } = await goBack();
    failed(what, base, output, after, keepBuild);
  };
  if (!o.ok) await undo(o.late ? `The installation of version ${version} ran out of time` : `Version ${version} could not be installed`, o.output);

  const products = record.pending.products;
  const trouble = await waitFor(limit, async () => {
    try {
      const now = ask('status');
      if (now.version !== version) return `mandalia says it is version ${now.version}.`;
      const closed = await closedOf(products, now);
      return closed.length ? `These products do not open again: ${closed.join(', ')}.` : '';
    } catch (error) {
      return error.message;
    }
  });
  if (trouble) await undo(`Version ${version} did not come up after it was installed`, `${o.output}\n${trouble}`);
  record.pending.installed = true;
  save();
  forget();
}

/** Brings the version's commit into this folder's main, without losing what arrived meanwhile. */
function bring(commit) {
  if (contains('refs/heads/main', commit)) return;
  const again = 'The next run goes on from here.';
  if (tryGit(['symbolic-ref', '-q', 'HEAD']).stdout.trim() !== 'refs/heads/main') throw new Stop(`This folder is not on main, so the new version was not brought into it. ${again}`, 2);
  if (tryGit(['rev-parse', '-q', '--verify', 'MERGE_HEAD']).ok) throw new Stop(`This folder is in the middle of joining changes, so the new version was not brought into it. ${again}`, 2);
  git(['fetch', '-q', '--no-tags', copy, 'main']);
  const o = tryGit(['merge', '-q', '--ff', '--no-edit', '-m', 'Join in the newest version', commit]);
  if (o.ok) return;
  tryGit(['merge', '--abort']);
  throw new Stop(`The new version could not be joined with the newer work in this folder: ${lastLine(o.stderr || o.stdout)} ${again}`, 2);
}

/** What is left once a version is installed: into the folder, to GitHub, and published. */
function finish() {
  const { version, commit, finished } = record.pending;
  bring(commit);
  send();
  if (!published().some((r) => r.version === version)) {
    const trouble = keyTrouble();
    if (trouble) throw new Stop(trouble);
    const o = run('sh', ['release/publish.sh', '--yes', distOf(version).replaceAll('\\', '/')], { step: `publishing version ${version}`, env: { ...clean, MANDALIA_KEY: keyFile }, timeout: 2 * HOUR });
    if (!o.ok) throw new Stop(`Version ${version} is installed but could not be published: ${lastLine(o.stderr || o.stdout)} The next run goes on from here.`, 2);
  }
  // mandalia's board says which version each finished ticket went out in.
  if (finished) mandalia('release', 'done', keyNames()[0], version, ...finished);
  delete record.pending;
  delete record.tried;
  record.failures = 0;
  save();
  removeCopy();
  say(`Version ${version} is released.`);
}

/** Goes on with a release an earlier run began. False when there is none to go on with. */
async function resume() {
  const p = record.pending;
  if (!p) return false;
  const newest = published()[0];
  if (!existsSync(join(distOf(p.version), 'release.json')) || (newest && compare(newest.version, p.version) > 0)) {
    say(`Version ${p.version}, begun earlier, is given up: ${existsSync(distOf(p.version)) ? 'a newer one is published' : 'its files are gone'}.`);
    delete record.pending;
    save();
    forget();
    return false;
  }
  if (dry) {
    say(`Would go on with version ${p.version}: ${p.installed ? 'it is installed and not published yet' : 'it is built and not installed yet'}.`);
    return true;
  }
  if (!p.installed) {
    const trouble = keyTrouble();
    if (trouble) throw new Stop(trouble);
    await install();
  }
  finish();
  return true;
}

async function main() {
  if (args.some((a) => a !== '--dry-run' && a !== '--again')) throw new Stop('Use: node release/auto.mjs [--dry-run] [--again]');
  if (!dry) {
    mkdirSync(home, { recursive: true, mode: 0o700 });
    lock(home, 'lock.', new Stop('Another release run is going on. This one does nothing.'));
    logging = true;
  }
  if (existsSync(recordFile)) {
    try {
      record = JSON.parse(readFileSync(recordFile, 'utf8'));
    } catch {
      throw new Stop('The record in ~/.mandalia-release/record.json cannot be read. Look at it, or remove it.');
    }
  }
  if (args.includes('--again')) {
    record.failures = 0;
    delete record.tried;
    save();
  }
  // A copy that no release is waiting for, left by a run broken off as it ended.
  if (!dry && !record.pending) forget();
  if (!dry) report();
  if (record.failures >= FAILURES) throw new Stop(`No release: ${FAILURES} in a row failed. When the cause is gone, run: node release/auto.mjs --again`);
  if (await resume()) return;

  send();
  const base = git(['rev-parse', '--verify', 'refs/heads/main']);
  if (base === record.tried) return say('No release: this state of main failed before. It is tried again when there is newer work, or with --again.');
  const trouble = keyTrouble();
  if (trouble) throw new Stop(trouble);
  const decision = decide(base);
  if (decision.wait) return say(`No release: ${decision.wait}`);
  if (dry) {
    const next = run(process.execPath, [join(root, 'release', 'version.mjs'), 'next', decision.kind, ask('status').version]);
    if (!next.ok) throw new Stop(lastLine(next.stderr));
    return say(`Would release version ${next.stdout.trim()}, because ${decision.why}\nWhat people would read:\n${decision.notes}`);
  }
  say(`Releasing, because ${decision.why}`);
  build(base, decision);
  await install();
  finish();
}

try {
  await main();
} catch (error) {
  say(error instanceof Stop ? error.message : `It stopped: ${lastLine(error.message)}`);
  process.exitCode = error.code === 2 ? 2 : 1;
}
