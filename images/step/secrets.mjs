// The look for what must not leave this computer, or become public: one list for mandalia's own
// release (release/common.mjs) and for the products' copies on GitHub (scan.mjs).
import { createHash } from 'node:crypto';
import { homedir } from 'node:os';

// ---- secrets and personal data -------------------------------------------------------------

export const KEYS = [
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

// In a file that lists packages, what follows a name is mostly its version, and the name can end like
// a password's. A version or a range of them, with a point or a sign in front, so not a bare number.
const PACKAGE_LISTS = /(^|\/)(package(-lock)?\.json|npm-shrinkwrap\.json|pnpm-lock\.yaml|Cargo\.toml)$/;
const NUMBERS = 'v?(?:\\d+|[xX*])(?:\\.(?:\\d+|[xX*]))*(?:-[0-9A-Za-z.-]+)?(?:\\+[0-9A-Za-z.-]+)?';
const ONE_VERSION = `(?:(?:\\^|~>?|[<>]=?|=)\\s*${NUMBERS}|(?=v?\\d+\\.)${NUMBERS})`;
const VERSIONS = new RegExp(`^${ONE_VERSION}(?:(?:\\s*(?:\\|\\||,)\\s*|\\s+-\\s+|\\s+)${ONE_VERSION})*$`);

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
export const homes = (() => {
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

// A font's licence has to travel with it, and names its author. Only such a notice, in a library:
// its copies, and the folders it shares (`shared`), which are what its package holds.
const NOTICE_FILE = /(^|\/)vendor\/[^/]+\/fonts\/LICENSE[^/]*$/;
const isNotice = (file, shared) => NOTICE_FILE.test(file) || shared.some((folder) => file.startsWith(`${folder}/fonts/LICENSE`) && !file.slice(folder.length + 7).includes('/'));

/** A file of tests, where made-up passwords stand. */
export const isTest = (file) => /(^|\/)tests?\//.test(file) || /\.test\.\w+$/.test(file);
/** Stands for a finding, so that the person's word on it is known again. The value is nowhere else. */
export const fingerprint = (kind, file, line) => createHash('sha256').update(`${kind}\0${file}\0${line.trim()}`).digest('hex');

/** What a line holds that must not become public, or nothing. */
export function secretIn(line, file = '', inTest = false, shared = []) {
  for (const [what, pattern] of KEYS) if (pattern.test(line)) return what;
  if (holdsHome(line)) return "this computer's home folder";
  const notice = isNotice(file, shared) && /^Copyright \(c\) /.test(line);
  if (!notice && (line.match(EMAIL) ?? []).some((a) => !harmless(a))) return 'an email address';
  const program = PROGRAM.test(file);
  const packages = PACKAGE_LISTS.test(file);
  for (const pattern of [...PASSWORDS, ...(program ? [IN_A_TEXT] : ELSEWHERE)]) {
    for (const { groups } of line.matchAll(pattern)) {
      const { q, v } = groups;
      if (NO_PASSWORD.test(v) || filledIn(v, Boolean(q), program) || (inTest && STAND_INS.includes(v)) || (packages && VERSIONS.test(v))) continue;
      return 'a password';
    }
  }
  return null;
}
