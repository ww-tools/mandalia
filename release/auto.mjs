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
import { spawnSync } from 'node:child_process';
import { createPrivateKey, createPublicKey } from 'node:crypto';
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { homes, lock, secretIn } from './common.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const repo = readFileSync(new URL('repository', import.meta.url), 'utf8').trim();
const home = join(homedir(), '.mandalia-release');
const copy = join(home, 'copy');
const recordFile = join(home, 'record.json');
const logFile = join(home, 'log');
const port = Number(process.env.MANDALIA_RELEASE_PORT || 7700);
const limit = Number(process.env.MANDALIA_RELEASE_WAIT || 600_000);
const args = process.argv.slice(2);
const dry = args.includes('--dry-run');
const HOURS = 20;
const FAILURES = 3;
const TICKET = 'A release could not be made';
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

function run(program, list, { cwd = root, env = clean, timeout = 300_000 } = {}) {
  const o = spawnSync(program, list, { cwd, env, timeout, encoding: 'utf8', maxBuffer: 2 ** 27, stdio: ['ignore', 'pipe', 'pipe'] });
  return { ok: o.status === 0, code: o.status, stdout: o.stdout ?? '', stderr: o.stderr || String(o.error?.message ?? '') };
}

/** A long run whose output goes to a file, so that none is too much. */
function long(program, list, { cwd, env = clean }) {
  const file = join(home, 'step.log');
  const out = openSync(file, 'w');
  const o = spawnSync(program, list, { cwd, env, timeout: 4 * HOUR, stdio: ['ignore', out, out] });
  closeSync(out);
  const output = readFileSync(file, 'utf8');
  return { ok: o.status === 0, output: o.error ? `${output}\n${o.error.message}` : output };
}

const lastLine = (text) => scrub(String(text).trim().split('\n').at(-1) ?? '').slice(0, 300);

function tryGit(list, cwd = root) {
  return run('git', ['-C', cwd, '-c', 'core.quotePath=false', ...list]);
}
function git(list, cwd = root) {
  const o = tryGit(list, cwd);
  if (!o.ok) throw new Stop(`git ${list[0]} failed: ${lastLine(o.stderr)}`);
  return o.stdout.trim();
}
const contains = (newer, older) => tryGit(['merge-base', '--is-ancestor', older, newer]).ok;

function mandalia(...list) {
  const o = run('docker', ['exec', 'mandalia-engine', 'mandalia', ...list]);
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
const openTickets = () => ask('ticket', 'list', '--product', 'MAND', '--status', 'backlog,todo,in_progress,in_review,needs_you');

// ---- what must not be shown ----------------------------------------------------------------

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
  return t.split(/\r?\n|\r/).map((line) => (secretIn(line) ? '(a line with a secret or personal data was left out)' : line)).join('\n');
}

const tail = (output) => scrub(output).split('\n').filter((l) => l.trim()).slice(-40).map((l) => l.slice(0, 300)).join('\n').slice(-6000);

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
  const o = run(process.execPath, [join(root, 'release', 'github.mjs'), ...(dry ? ['--dry-run'] : [])], { timeout: HOUR });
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

/** The tickets finished since a commit that change something a person gets. */
function news(since, base) {
  const keys = new Set();
  const range = since ? [base, `^${since}`] : [base];
  for (const line of git(['log', '--first-parent', '--reverse', '--format=%H%x09%P%x09%s', ...range]).split('\n').filter(Boolean)) {
    const [id, parents, ...title] = line.split('\t');
    const key = /^(MAND-\d+):/.exec(title.join('\t'))?.[1];
    if (!key) continue;
    const [first] = parents.split(' ');
    const files = git(['diff-tree', '-r', '-z', '--name-only', '--no-renames', '--no-commit-id', ...(first ? [first, id] : ['--root', id])]).split('\0').filter(Boolean);
    if (files.some(noticed)) keys.add(key);
  }
  return [...keys].map((key) => ask('ticket', 'show', key).ticket);
}

/** The keys of the tickets that hold a release up: being built, or about to be. An epic is never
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

const repair = (t) => t.type === 'bug' || (t.labels ?? []).includes('found-while-building');

/** What people read about a version: the first sentence of each summary, what is new first. */
function notesOf(tickets) {
  const lines = [...tickets]
    .sort((a, b) => Number(repair(a)) - Number(repair(b)))
    .map((t) => {
      const text = String(t.plain_summary ?? '').replace(/\s*\(?\bMAND-\d+\b\)?:?/g, '').replace(/\s+/g, ' ').trim();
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
  const tickets = news(newest ? commitOf(newest.version) : null, base);
  if (!tickets.length) return { wait: `nothing a person would notice is new${newest ? ` since version ${newest.version}` : ''}.` };
  const working = busy(openTickets());
  if (working.length) return { wait: `work is still going on (${working.slice(0, 5).join(', ')}${working.length > 5 ? ' and more' : ''}).` };
  const urgent = tickets.some((t) => repair(t) && t.priority === 'highest');
  if (newest && !urgent && Date.now() - newest.at < HOURS * HOUR) return { wait: `the last one is less than ${HOURS} hours old.` };
  const why = `${tickets.map((t) => t.key).join(', ')} ${tickets.length === 1 ? 'is' : 'are'} new${urgent ? ', with an urgent repair' : ''} and no work is going on.`;
  return { kind: tickets.every(repair) ? 'repair' : 'new', notes: notesOf(tickets), why };
}

// ---- making it -----------------------------------------------------------------------------

/** Files the ticket about a failed release, unless one is open. Kept for the next run if it cannot. */
function report() {
  if (!record.report) return;
  try {
    if (!openTickets().some((t) => t.title === TICKET)) {
      mandalia('ticket', 'add', '--product', 'MAND', '--title', TICKET, '--body', record.report, '--type', 'bug', '--priority', 'highest');
      say('A ticket about it was added to MAND.');
    }
    delete record.report;
    save();
  } catch (error) {
    if (!(error instanceof Stop)) throw error;
    say('The ticket about it could not be added yet. The next run tries again.');
  }
}

/** A check, build or installation that did not work: nothing is published. */
function failed(what, base, output) {
  const lines = tail(output);
  record.failures += 1;
  record.tried = base;
  delete record.pending;
  record.report = `${what}, with main at ${base.slice(0, 8)}. Nothing was published. The last lines it printed:\n\n${lines}`;
  save();
  rmSync(copy, { recursive: true, force: true });
  say(lines);
  report();
  const stopped = record.failures >= FAILURES ? ` That is ${FAILURES} in a row, so it stops until you run it with --again.` : '';
  throw new Stop(`${what}. Nothing was published.${stopped}`);
}

/** The products that are running and whose page opens. */
async function opening(slugs) {
  const open = await Promise.all(slugs.map((slug) => new Promise((done) => {
    const r = request({ host: '127.0.0.1', port, path: '/', headers: { host: `${slug}.localhost:${port}` }, timeout: 5000 }, (answer) => {
      answer.resume();
      done(answer.statusCode < 500);
    });
    r.on('timeout', () => r.destroy());
    r.on('error', () => done(false));
    r.on('close', () => done(false));
    r.end();
  })));
  return slugs.filter((_, i) => open[i]);
}

/** Checks and builds the version in a copy of main. */
function build(base, decision) {
  rmSync(copy, { recursive: true, force: true });
  git(['clone', '-q', '--no-checkout', '-c', 'core.autocrlf=false', root, copy]);
  git(['checkout', '-q', '-B', 'main', base], copy);
  for (const name of ['user.name', 'user.email']) {
    const value = tryGit(['config', name]).stdout.trim();
    if (value) git(['config', name, value], copy);
  }
  const next = run(process.execPath, [join(copy, 'release', 'version.mjs'), 'next', decision.kind], { cwd: copy });
  if (!next.ok) throw new Stop(lastLine(next.stderr));
  const version = next.stdout.trim();
  const notes = join(home, 'notes.txt');
  writeFileSync(notes, `${decision.notes}\n`);
  say(`Checking and building version ${version}. This takes a while.`);
  const o = long('sh', ['release/update.sh', version, notes.replaceAll('\\', '/')], { cwd: copy });
  if (!o.ok) failed(`The check or build of version ${version} failed`, base, o.output);
  record.pending = { version, base, commit: git(['rev-parse', 'HEAD'], copy) };
  save();
}

const distOf = (version) => join(copy, 'dist', `mandalia-${version}`);

async function install() {
  const { version, base } = record.pending;
  const state = ask('status');
  // Kept, so that a run broken off in the middle still knows what ran before.
  record.pending.products ??= await opening(state.products.filter((p) => p.run_state === 'running').map((p) => p.slug));
  save();
  say(`Installing version ${version}.`);
  const dist = distOf(version).replaceAll('\\', '/');
  const o = process.platform === 'win32'
    ? long('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', `${dist}/install.ps1`, '-Yes', '-NoOpen'], { cwd: home })
    : long('sh', [`${dist}/install.sh`], { cwd: home, env: { ...clean, YES: '1', NO_OPEN: '1' } });
  if (!o.ok) failed(`Version ${version} could not be installed`, base, o.output);

  const products = record.pending.products;
  const end = Date.now() + limit;
  let trouble;
  for (;;) {
    try {
      const now = ask('status');
      const open = await opening(products);
      const closed = products.filter((p) => !open.includes(p));
      trouble = now.version !== version ? `mandalia says it is version ${now.version}.` : closed.length ? `These products do not open again: ${closed.join(', ')}.` : '';
    } catch (error) {
      trouble = error.message;
    }
    if (!trouble || Date.now() >= end) break;
    await new Promise((next) => setTimeout(next, Math.min(2000, limit / 10)));
  }
  if (trouble) failed(`Version ${version} did not come up after it was installed`, base, `${o.output}\n${trouble}`);
  record.pending.installed = true;
  save();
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
  const { version, commit } = record.pending;
  bring(commit);
  send();
  if (!published().some((r) => r.version === version)) {
    const trouble = keyTrouble();
    if (trouble) throw new Stop(trouble);
    const o = run('sh', ['release/publish.sh', '--yes', distOf(version).replaceAll('\\', '/')], { env: { ...clean, MANDALIA_KEY: keyFile }, timeout: 2 * HOUR });
    if (!o.ok) throw new Stop(`Version ${version} is installed but could not be published: ${lastLine(o.stderr || o.stdout)} The next run goes on from here.`, 2);
  }
  delete record.pending;
  delete record.tried;
  record.failures = 0;
  save();
  rmSync(copy, { recursive: true, force: true });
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
    const next = run(process.execPath, [join(root, 'release', 'version.mjs'), 'next', decision.kind]).stdout.trim();
    return say(`Would release version ${next}, because ${decision.why}\nWhat people would read:\n${decision.notes}`);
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
