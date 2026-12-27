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
import { linkSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir, uptime } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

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

const shown = new Map();
function ticket(key) {
  if (!shown.has(key)) {
    const container = `${process.env.MANDALIA_NAME || 'mandalia'}-engine`;
    const o = run('docker', ['exec', container, 'mandalia', 'ticket', 'show', key, '--json']);
    let answer;
    try {
      answer = o.ok ? JSON.parse(o.stdout) : null;
    } catch {
      answer = null;
    }
    if (!answer?.ticket) throw new Stop(`mandalia did not answer about ${key}. Is it running? ${firstLine(o.stderr)}`, 2);
    shown.set(key, answer);
  }
  return shown.get(key);
}

// ---- what a pull request says --------------------------------------------------------------

const ticketOf = (title) => /^(MAND-\d+):/.exec(title)?.[1];
const oneLine = (text, most) => {
  const t = String(text).replace(/\s+/g, ' ').trim();
  return t.length > most ? `${t.slice(0, most - 1)}…` : t;
};

/** What the ticket's attempts say, or why this commit may not be sent. Never comments, body or proof. */
function report(commit, key) {
  const { ticket: t, attempts = [] } = ticket(key);
  const finished = [...attempts].sort((a, b) => b.id - a.id).filter((a) => a.state === 'finished');
  const review = finished.find((a) => a.kind === 'review' && (a.outcome === 'ok' || a.outcome === 'work'));
  if (review?.outcome !== 'ok') {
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
  const found = (review.findings ?? []).map((f) => `- ${oneLine(f.claim, 200)}`);
  return [
    oneLine(t.plain_summary || 'No summary was written.', 600),
    '',
    checks.length ? `Checks passed: ${checks.join(', ')}.` : 'Checks: no passed run is on record.',
    found.length ? `The review passed, and noted:\n${found.slice(0, 8).join('\n')}` : 'The review passed and found nothing.',
  ].join('\n');
}

function describe(commit) {
  const key = ticketOf(commit.title);
  return key ? report(commit.id, key) : 'This change has no ticket (a new version, a change by the owner, or two lines of work joined), so there is no check or review to report.';
}

// ---- secrets and personal data -------------------------------------------------------------

const KEYS = [
  ['a private key', /-----BEGIN [A-Z0-9 ]*PRIVATE KEY( BLOCK)?-----/],
  ['an Anthropic token', /sk-ant-[A-Za-z0-9_-]{16,}/],
  ['a GitHub token', /gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}/],
  ['an AWS key', /\b(AKIA|ASIA)[0-9A-Z]{16}\b/],
  ['a Google key', /AIza[0-9A-Za-z_-]{35}|GOCSPX-[A-Za-z0-9_-]{20,}|ya29\.[A-Za-z0-9_-]{30,}/],
  ['a Slack token', /xox[a-z]-[A-Za-z0-9%+/-]{10,}|xapp-\d-[A-Za-z0-9-]{10,}|hooks\.slack\.com\/services\/T\w+\/B\w+\/\w{16,}/],
];
// The one list of such names; every rule below is made from it.
const WORDS = 'password|passwd|passphrase|pwd|secret|api[_-]?key|access[_-]?key|(?:auth|access|api|session)[_-]?token';
// "pass" only where a name ends in it (dbPass, DB_PASS, pass2), and not in words like bypass.
const SHORT_NAME = '(?<!by|com|tres|sur|over|under)pass(?![a-z0-9_-]*[a-z])';
const NAME = `(?:${WORDS}|${SHORT_NAME})`;
const QUOTED = '(?:[rbfu]{1,2}#*)?(?<q>["\'`])(?<v>(?:(?!\\k<q>).){3,}?)\\k<q>';
// What may stand around a value in quotation marks and still make it that value.
const WRAP = '&?(?:process\\.env[\\w.]*\\s*(?:\\|\\||\\?\\?)\\s*)?(?:(?:String::from|SecretString::(?:from|new)|Secret::new|Zeroizing::new|Cow::from|Buffer\\.from|Some|Ok|String)\\(\\s*)*&?';
const BARE = '(?<v>[^\\s"\'`,;)\\]}\\\\]+)';
// In any file.
const PASSWORDS = [
  // A name like that, given or compared with a value in quotation marks
  `${NAME}[\\w-]*(?:\\.\\w+\\(\\))*["'\`]?\\]?\\s*(?::\\s*[\\w&'<>\\[\\]| .]{1,40}?(?==))?\\s*(?:===|!==|==|!=|=>|:=|\\?\\?=?|\\|\\|=?|=|:)\\s*${WRAP}${QUOTED}`,
  // The same the other way round
  `${QUOTED}\\s*(?:===|!==|==|!=)\\s*[\\w.]*${NAME}`,
  // A call that sets it by name
  `\\b(?:env|set_var|set|setItem|insert|header|append)\\(\\s*["'\`][\\w-]*${NAME}[\\w-]*["'\`]\\s*,\\s*${WRAP}${QUOTED}`,
  // A method that takes it: .password("..."), .set_password(Some("...")). Not .pass("..."), which
  // is how tests report.
  `(?:\\.|\\b(?:set|with)\\w*?|\\.\\w+_)(?:${WORDS})\\(\\s*${WRAP}${QUOTED}`,
  // A command's option
  `--${NAME}(?:=|\\s+(?=[^\\s"'\`]*\\d))${BARE}`,
].map((p) => new RegExp(p, 'gi')).concat(
  // A name in capitals and a value, as in a file of settings or a command
  new RegExp(`${NAME.toUpperCase()}[A-Z0-9_]*=${BARE}`, 'g'),
  // An address that carries a name and a password
  /\b[a-z][a-z0-9+.-]*:\/\/[^\s/:@"'`]+:(?<v>[^\s/@"'`]+)@/gi,
);
// In a program a value without quotation marks is mostly the name of something else, so only one
// written inside a text counts there: "host=db password=..."
const PROGRAM = /\.(rs|[cm]?[jt]sx?|py|go|java|kt|rb|php|cs|swift|c|h|cpp)$/i;
// The texts before it are stepped over whole, so that the end of one is not taken as the start.
const IN_A_TEXT = new RegExp(`^(?:[^"'\`]|"[^"]*"|'[^']*'|\`[^\`]*\`)*?["'\`][^"'\`]*?(?<![\\w.])${NAME}=${BARE}`, 'gi');
// Everywhere else (a script, settings, notes, a message) no quotation marks are needed.
const ELSEWHERE = [
  // password=value
  `${NAME}(?!\\w*(?:file|path|dir|name|url|type|mode|length|field)=)[\\w-]*=${BARE}`,
  // A line that is one setting: password: value
  `^\\s*(?:-\\s+|export\\s+)?[\\w.-]*${NAME}[\\w.-]*(?<!file|path|dir|name|url|type|mode|length|field)\\s*[:=]\\s*(?<v>[^\\s"'{\\[#|>&*][^\\s#,;]*)\\s*(?:#.*)?$`,
  // A line of a Dockerfile
  `^\\s*(?:ENV|ARG)\\s+\\w*${NAME}\\w*\\s+${BARE}\\s*$`,
].map((p) => new RegExp(p, 'gi'));
const STAND_INS = ['test', 's3cret'];
// Words that say what a thing is, and are not a password.
const NO_PASSWORD = /^(true|false|null|none|undefined|string|number|boolean|object|yes|no|\*+|\.\.\.)$/i;

/** Whether the value is filled in from elsewhere: ${X}, $X, $(..), %X%, {x}, <x>. */
function filledIn(value, quoted, program) {
  if (!quoted) return /^(\$|%\w+%|\{|<|process\.env)/.test(value);
  // In a program "$abc" is only text; a script fills it in.
  const dollar = program ? /\$(?:[A-Z_][A-Z0-9_]*|\d)(?![A-Za-z0-9_])/g : /\$(?:env:)?\w+/g;
  const rest = value.replace(/\$\{[^}]*\}|\$\([^)]*\)|%\w+%|\{[\w.:?]*\}|<[^<>]*>|process\.env\.\w+/g, '').replace(dollar, '');
  // Nothing but that, and signs between.
  return rest !== value && !/[A-Za-z0-9]/.test(rest);
}

const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}(?![A-Za-z0-9-])/g;
function harmless(address) {
  const [local, domain] = address.toLowerCase().split('@');
  return /(^|\.)(example|test|invalid|localhost|local|internal)$/.test(domain)
    || /(^|\.)example\.(com|org|net)$/.test(domain)
    || /^(no-?reply|donotreply)$/.test(local) || /(^|\.)no-?reply\./.test(domain)
    || (local === 'git' && domain === 'github.com')
    // A picture for sharp screens: icon@2x.png
    || /^\dx\.(png|jpe?g|webp|gif|svg)$/.test(domain);
}

const plain = (text) => text.replace(/\\+/g, '/').toLowerCase();
const homes = (() => {
  const home = plain(homedir()).replace(/\/+$/, '');
  if (!home) return [];
  // C:\Users\x is /c/Users/x in Git's sh.
  const drive = /^([a-z]):(\/.*)/.exec(home);
  return drive ? [home, `/${drive[1]}${drive[2]}`, `/mnt/${drive[1]}${drive[2]}`] : [home];
})();
const holdsHome = (text) => {
  const t = plain(text);
  return homes.some((home) => {
    for (let at = t.indexOf(home); at >= 0; at = t.indexOf(home, at + 1)) if (!/^[\w-]/.test(t.slice(at + home.length))) return true;
    return false;
  });
};

/** What a line holds that must not become public, or nothing. */
function secretIn(line, file = '', inTest = false) {
  for (const [what, pattern] of KEYS) if (pattern.test(line)) return what;
  if (holdsHome(line)) return "this computer's home folder";
  if ((line.match(EMAIL) ?? []).some((a) => !harmless(a))) return 'an email address';
  const program = PROGRAM.test(file);
  for (const pattern of [...PASSWORDS, ...(program ? [IN_A_TEXT] : ELSEWHERE)]) {
    for (const { groups } of line.matchAll(pattern)) {
      const { q, v } = groups;
      if (!NO_PASSWORD.test(v) && !filledIn(v, Boolean(q), program) && !(inTest && STAND_INS.includes(v))) return 'a password';
    }
  }
  return null;
}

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
    if (!/^(mand-\d+|version-\d+\.\d+\.\d+|change)(-[0-9a-f]{8})?$/.test(name) || !sent.has(id) || !contains(theirs, id)) continue;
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

// ---- one run at a time ---------------------------------------------------------------------

// Numbered files: the next number can be made by only one, so a dead run's lock is never
// removed from under a new one.
const lockName = `mandalia-github-${createHash('sha256').update(root).digest('hex').slice(0, 12)}.`;
const locks = () => readdirSync(tmpdir()).filter((f) => f.startsWith(lockName) && /\.\d+$/.test(f)).map((f) => ({ file: join(tmpdir(), f), n: Number(f.slice(lockName.length)) }));

function alive({ file }) {
  try {
    // Made before this computer started, its number may belong to another program by now.
    if (statSync(file).mtimeMs < Date.now() - uptime() * 1000 - 60_000) return false;
    process.kill(Number(readFileSync(file, 'utf8')), 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
}

function lock() {
  const mine = join(tmpdir(), `${lockName}new-${process.pid}`);
  writeFileSync(mine, String(process.pid));
  const busy = new Stop('Another run is sending to GitHub right now. This one does nothing.');
  try {
    for (let i = 0; i < 5; i++) {
      const before = locks();
      if (before.some(alive)) throw busy;
      const file = join(tmpdir(), `${lockName}${Math.max(0, ...before.map((l) => l.n)) + 1}`);
      try {
        linkSync(mine, file);
      } catch (error) {
        if (error.code === 'EEXIST') continue;
        throw error;
      }
      process.on('exit', () => rmSync(file, { force: true }));
      if (locks().some((l) => l.file !== file && alive(l))) throw busy;
      for (const old of locks()) if (old.file !== file) rmSync(old.file, { force: true });
      return;
    }
    throw busy;
  } finally {
    rmSync(mine, { force: true });
  }
}

function main() {
  if (args.some((a) => a !== '--dry-run')) throw new Stop('Use: node release/github.mjs [--dry-run]');
  lock();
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
