// Fails on an unused export or file of the interface: `node scripts/unused.mjs`. Run by `npm run check`.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { listFiles, readText, someOf } from './read.ts';
import { unused } from './unused-lib.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/** `src/api/types.ts` writes down the whole contract with the kernel: these parts of it have no user in the interface yet. */
const CONTRACT = [
  'Iso Cursor ListQuery ValidationErrorBody UsageMeterUnit CreateProjectBody CheckResult DoneWhen',
  'ChoiceOption CreateDraftBody ReviseDraftBody StartDraftResponse UndoState TicketQuery CreateTicketBody RestartTicketBody',
  'CancelTicketResponse UndoTicketResponse AnswerButton AnswerQuestionBody DecideApprovalBody ActivityQuery StartPipelineBody AttemptDetail',
  'AttemptLogChunk UsageWindow IncidentState IncidentReplay WorkerTokenResponse CONFIG_SECTIONS ConfigPatch SecretTestResult',
  'SetupStepState SetupStepInfo ProveState AuthLogin ProbeResult Catalogue BackupRestoreResponse',
  'UpgradeCheckBody ParityRow ParityTable TicketDiff RunArtifacts TickPhase Heartbeat',
  'DoctorReport HostRepo RestartResponse',
].join(' ').split(' ');

/** Exports and files that stay although nothing here imports them: `path:name` or `path`, with why. */
const KEEP = {
  'scripts/gen-mark.mjs': 'run by hand when the drawings of the mark change',
  'src/extensions/host-context.ts:SlotAttributes': 'copied into the types file that module authors compile against',
  ...Object.fromEntries(CONTRACT.map((name) => [`src/api/types.ts:${name}`, 'part of the contract with the kernel'])),
};

/** Folders that hold no source of the interface: generated types, themes, lint fixtures, test output. */
const NOT_SOURCE = ['themes', 'extension-types', 'scripts/fixtures', 'browser/results'];

const all = listFiles(root, (at, name) => !['node_modules', 'dist'].includes(name) && !NOT_SOURCE.includes(at));
const sources = all.filter((at) => /\.(ts|tsx|mjs|js|jsx|cjs)$/.test(at));
someOf(sources.filter((at) => at.startsWith('src/')), 'source file of the interface', path.join(root, 'src'));
const files = new Map(sources.map((at) => [at, readText(path.join(root, at))]));

// What is used by being there: the pages' scripts, tests, tool configuration and scripts.
const pages = someOf(all.filter((name) => !name.includes('/') && name.endsWith('.html')), 'page', root);
const scripts = pages.flatMap((page) => [...readText(path.join(root, page)).matchAll(/<script[^>]*\ssrc="\/?([^"]+)"/g)].map((m) => m[1]));
// A script is used when `npm run`, the browser tests or the build run it.
const commands = [
  ...Object.values(JSON.parse(readText(path.join(root, 'package.json'))).scripts),
  readText(path.join(root, 'browser/playwright.config.ts')),
].join('\n');
const run = [...commands.matchAll(/scripts\/[\w.-]+\.mjs/g)].map((m) => m[0]);
const entries = new Set([
  ...scripts,
  ...run,
  'src/test/setup.ts',
  ...[...files.keys()].filter((f) => /\.(test|spec)\.(ts|tsx|mjs)$|\.config\.(ts|js|mjs)$|\.d\.ts$/.test(f)),
]);

const problems = unused(files, entries, KEEP);
for (const problem of problems) console.log(problem);
if (problems.length === 0) console.log(`ok    no unused export or file (${String(files.size)} files)`);
process.exit(problems.length === 0 ? 0 : 1);
