// The configuration schema the mock serves: every key of config.toml and personal.toml (spec 06), each with
// the fields spec 11-app section 5 lists ("One schema"). The kernel generates the real one from its parser.
import type { ConfigField, ConfigFieldType, ConfigSchema, ConfigSection, ConfigSectionId, ConfigValue, Problem } from '../types.ts';

const choices = (...pairs: [string, string][]): { id: string; label: string }[] => pairs.map(([id, label]) => ({ id, label }));

interface Def {
  key: string;
  section: ConfigSectionId;
  file?: ConfigField['file'];
  label: string;
  help: string;
  type: ConfigFieldType;
  default: ConfigValue;
  level?: 'simple' | 'advanced';
  restart?: boolean;
  dangerous?: string;
  fileOnly?: string;
  readable?: boolean;
}

const int = (min: number, max: number, unit: string | null = null): ConfigFieldType => ({ kind: 'int', min, max, unit });
const text = (max: number): ConfigFieldType => ({ kind: 'text', max_length: max, pattern: null });

const DEFS: Def[] = [
  { key: 'instance.name', section: 'general', label: 'Name of this installation', help: 'Shown at the top of the window.', type: text(60), default: 'home' },
  { key: 'instance.timezone', section: 'general', label: 'Time zone', help: 'Used for times and for schedules.', type: text(60), default: 'UTC' },
  { key: 'instance.start_at_login', section: 'general', label: 'Start when I sign in', help: 'mandalia starts quietly, without opening a window.', type: { kind: 'bool' }, default: true },
  { key: 'instance.port', section: 'general', label: 'Port', help: 'The port the window talks to, on this computer only.', type: int(1024, 65535), default: 7700, level: 'advanced', restart: true },
  { key: 'instance.data_dir', section: 'general', label: 'Data folder', help: 'Where mandalia keeps its own data.', type: { kind: 'folder' }, default: '/data', level: 'advanced', fileOnly: 'It is chosen when mandalia is set up and cannot be moved from here.' },
  { key: 'projects.home', section: 'folders', label: 'Where new projects go', help: 'Each new project gets its own folder here.', type: { kind: 'folder' }, default: 'C:\\Users\\you\\mandalia' },
  { key: 'runtime.main.api_key', section: 'ai_provider', label: 'AI provider key', help: 'Stored safely. It is never shown again after you save it.', type: { kind: 'secret_ref', secret_kind: 'api_key' }, default: null, readable: false },
  { key: 'forge.github.token', section: 'code_host', label: 'Code host access', help: 'Lets mandalia read and publish to your repositories.', type: { kind: 'secret_ref', secret_kind: 'token' }, default: null, readable: false },
  { key: 'forge.github.api_url', section: 'code_host', label: 'Code host address', help: 'Only for a company installation of the code host.', type: text(200), default: 'https://api.github.com', level: 'advanced' },
  { key: 'budget.reserve_for_human_percent', section: 'spending', label: 'Keep for you', help: 'New work is held back when this much of an allowance is left.', type: int(0, 90, 'percent'), default: 20, dangerous: 'With nothing kept back, workers can use the whole allowance and leave none for you.' },
  { key: 'budget.self_work_share_percent', section: 'spending', label: 'Share for work on mandalia itself', help: 'The most of the week\'s spending that may go to improving mandalia.', type: int(0, 100, 'percent'), default: 20, level: 'advanced' },
  { key: 'budget.weekly_floor', section: 'spending', label: 'A normal week\'s budget', help: 'The shares above are taken from the larger of this and what was spent.', type: { kind: 'number', min: 0, max: 100000, unit: null }, default: 100 },
  { key: 'budget.ticket_cost_ceiling.small', section: 'spending', label: 'Most for a small request', help: 'A request that would cost more stops and asks you.', type: { kind: 'number', min: 0, max: 1000, unit: null }, default: 3 },
  { key: 'budget.ticket_cost_ceiling.standard', section: 'spending', label: 'Most for a standard request', help: 'A request that would cost more stops and asks you.', type: { kind: 'number', min: 0, max: 1000, unit: null }, default: 10 },
  { key: 'budget.ticket_cost_ceiling.large', section: 'spending', label: 'Most for a large request', help: 'A request that would cost more stops and asks you.', type: { kind: 'number', min: 0, max: 1000, unit: null }, default: 25 },
  { key: 'policy.merge', section: 'automation', label: 'Publishing', help: 'Whether a checked change is published by itself or waits for your yes.', type: { kind: 'choice', choices: choices(['approval', 'Ask me first'], ['auto', 'Publish without asking']) }, default: 'approval', dangerous: 'Changes that pass their checks go into your project without waiting for you. You can still undo each one.' },
  { key: 'upgrade.mode', section: 'automation', label: 'New versions', help: 'What to do with a new version of mandalia that you have opened.', type: { kind: 'choice', choices: choices(['auto', 'Install by itself'], ['approval', 'Ask me first'], ['off', 'Never']) }, default: 'approval' },
  { key: 'policy.work_failures_escalate_at', section: 'automation', label: 'Failures before a larger effort', help: 'After this many failed tries a request moves to a larger effort.', type: int(1, 10), default: 2, level: 'advanced' },
  { key: 'policy.work_failures_diagnose_at', section: 'automation', label: 'Failures before the Troubleshooter', help: 'After this many failed tries the Troubleshooter reads what happened.', type: int(1, 10), default: 3, level: 'advanced' },
  { key: 'policy.work_failures_park_at', section: 'automation', label: 'Failures before it is set aside', help: 'After this many failed tries the request waits for you.', type: int(1, 20), default: 6, level: 'advanced' },
  { key: 'limits.max_parallel', section: 'workers', label: 'Workers at once', help: 'How many steps may run at the same time, across all projects.', type: int(1, 16), default: 4 },
  { key: 'limits.per_project', section: 'workers', label: 'Workers at once on one project', help: 'How many steps may run at the same time on one project.', type: int(1, 16), default: 2, level: 'advanced' },
  { key: 'limits.tick_seconds', section: 'workers', label: 'Seconds between checks', help: 'How often mandalia looks for work to start.', type: int(1, 60, 'seconds'), default: 5, level: 'advanced', restart: true },
  { key: 'runner.builtin.enabled', section: 'workers', label: 'Use the worker on this computer', help: 'Turn off to work only on other computers.', type: { kind: 'bool' }, default: true, restart: true },
  { key: 'runner.builtin.capacity', section: 'workers', label: 'Size of the worker on this computer', help: 'How much work this computer takes on at once.', type: int(1, 64), default: 8 },
  { key: 'instance.runner_listen', section: 'workers', label: 'Address for other computers', help: 'Leave empty to work on this computer only.', type: text(100), default: '', level: 'advanced', restart: true },
  { key: 'backup.every_hours', section: 'backups', label: 'Back up every', help: 'How often mandalia makes a backup by itself.', type: int(1, 168, 'hours'), default: 6 },
  { key: 'backup.keep', section: 'backups', label: 'Backups to keep', help: 'Older backups are removed.', type: int(1, 100), default: 14 },
  { key: 'backup.verify_restore', section: 'backups', label: 'Check that a backup restores', help: 'How often a backup is tried out on a spare copy.', type: { kind: 'choice', choices: choices(['weekly', 'Every week'], ['monthly', 'Every month'], ['never', 'Never']) }, default: 'weekly', level: 'advanced' },
  { key: 'retention.spend_days', section: 'backups', label: 'Days to keep spending records', help: 'How long the record of what each step cost is kept.', type: int(7, 3650, 'days'), default: 90, level: 'advanced' },
  { key: 'retention.verdicts_days', section: 'backups', label: 'Days to keep review results', help: 'How long the answers of the Reviewer on finished changes are kept.', type: int(1, 3650, 'days'), default: 30, level: 'advanced' },
  { key: 'retention.gate_results_days', section: 'backups', label: 'Days to keep check results', help: 'How long the results of the automatic checks are kept.', type: int(1, 3650, 'days'), default: 30, level: 'advanced' },
  { key: 'retention.eval_cases_days', section: 'backups', label: 'Days to keep saved examples', help: 'How long the cases kept to test the workers are kept.', type: int(1, 3650, 'days'), default: 365, level: 'advanced' },
  { key: 'questions.default_after_hours', section: 'automation', label: 'Hours before a question answers itself', help: 'A question whose answer can be changed later takes the recommended choice after this long. 0 means it always waits for you.', type: int(0, 9600, 'hours'), default: 24 },
  { key: 'telemetry.unopened_after', section: 'automation', label: 'Tries before an unread input is reported', help: 'When no worker opened something it was given this many times in a row, mandalia reports it.', type: int(1, 1000, 'attempts'), default: 20, level: 'advanced' },
  { key: 'modules.enabled', section: 'modules', label: 'Modules in use', help: 'Modules add pages and panels. With none, mandalia still works fully.', type: { kind: 'list', item: 'text', choices: null }, default: [], restart: true },
  // personal.toml: Look, and the name mandalia calls the person
  { key: 'you.name', section: 'look', file: 'personal', label: 'What mandalia calls you', help: 'Used only to greet you. Never sent anywhere.', type: text(40), default: '' },
  { key: 'you.greeting', section: 'look', file: 'personal', label: 'Greet me', help: 'Turn off for no greeting at all.', type: { kind: 'bool' }, default: true },
  { key: 'look.colours', section: 'look', file: 'personal', label: 'Colours', help: 'Six sets, each drawn for day and for lamplight.', type: { kind: 'choice', choices: choices(['pink-and-cream', 'Pink and cream'], ['gold-and-rose', 'Gold and rose'], ['strawberries-and-cream', 'Strawberries and cream'], ['sage-and-cream', 'Sage and cream'], ['plum-and-blush', 'Plum and blush'], ['linen-and-ink', 'Linen and ink']) }, default: 'pink-and-cream' },
  { key: 'look.light', section: 'look', file: 'personal', label: 'Light', help: 'By day, by lamplight, or whatever your computer uses.', type: { kind: 'choice', choices: choices(['system', 'Follow my computer'], ['day', 'By day'], ['lamplight', 'By lamplight']) }, default: 'system' },
  { key: 'look.typefaces', section: 'look', file: 'personal', label: 'Typefaces', help: 'Five pairs of letters for headings and text.', type: { kind: 'choice', choices: choices(['averia', 'Soft and bookish'], ['alegreya', 'Calligraphic'], ['clear', 'Clearest to read'], ['round', 'Round and friendly'], ['system', 'My computer\'s own']) }, default: 'averia' },
  { key: 'look.text_size', section: 'look', file: 'personal', label: 'Size of the words', help: 'Everything is laid out from this size.', type: { kind: 'choice', choices: choices(['small', 'Small'], ['regular', 'Regular'], ['large', 'Large'], ['largest', 'Largest']) }, default: 'regular' },
  { key: 'look.rows', section: 'look', file: 'personal', label: 'How much fits on a screen', help: 'Roomy rows or compact rows.', type: { kind: 'choice', choices: choices(['roomy', 'Roomy'], ['compact', 'Compact']) }, default: 'roomy' },
  { key: 'look.movement', section: 'look', file: 'personal', label: 'Movement', help: 'Follow your computer, or keep everything still.', type: { kind: 'choice', choices: choices(['system', 'Follow my computer'], ['still', 'Always still']) }, default: 'system' },
  { key: 'look.contrast', section: 'look', file: 'personal', label: 'Stronger contrast', help: 'A higher-contrast version of the chosen colours.', type: { kind: 'choice', choices: choices(['usual', 'Usual'], ['stronger', 'Stronger']) }, default: 'usual' },
  { key: 'look.paper_grain', section: 'look', file: 'personal', label: 'Paper grain', help: 'A faint paper texture behind the page.', type: { kind: 'bool' }, default: true },
  { key: 'notice.when_needed', section: 'look', file: 'personal', label: 'When something needs you', help: 'Nothing, a notice from the system, a soft sound, or both.', type: { kind: 'choice', choices: choices(['none', 'Nothing'], ['notice', 'A notice'], ['sound', 'A soft sound'], ['both', 'Both']) }, default: 'notice' },
  { key: 'notice.quiet_from', section: 'look', file: 'personal', label: 'Quiet from', help: 'No notice or sound after this time. Leave empty for no quiet hours.', type: { kind: 'time', format: 'hh:mm' }, default: '' },
  { key: 'notice.quiet_until', section: 'look', file: 'personal', label: 'Quiet until', help: 'Notices start again at this time.', type: { kind: 'time', format: 'hh:mm' }, default: '' },
  { key: 'activity.detail', section: 'look', file: 'personal', label: 'How much Activity says', help: 'Plain sentences only, or also the commands that were run.', type: { kind: 'choice', choices: choices(['plain', 'Plain sentences'], ['with-commands', 'Also the commands']) }, default: 'plain' },
  { key: 'home.landing', section: 'look', file: 'personal', label: 'What opens first', help: 'All projects, or the last one you used.', type: { kind: 'choice', choices: choices(['all-projects', 'All projects'], ['last-project', 'The last project']) }, default: 'all-projects' },
  { key: 'home.activity_shown', section: 'look', file: 'personal', label: 'Show Activity', help: 'Whether the Activity page is beside your requests.', type: { kind: 'bool' }, default: true },
  { key: 'formats.clock', section: 'look', file: 'personal', label: 'Clock', help: '12 or 24 hours.', type: { kind: 'choice', choices: choices(['system', 'My computer\'s'], ['12', '12 hours'], ['24', '24 hours']) }, default: 'system' },
  { key: 'formats.week_starts', section: 'look', file: 'personal', label: 'First day of the week', help: 'Used in calendars.', type: { kind: 'choice', choices: choices(['system', 'My computer\'s'], ['monday', 'Monday'], ['sunday', 'Sunday'], ['saturday', 'Saturday']) }, default: 'system' },
  { key: 'formats.date', section: 'look', file: 'personal', label: 'How a date is written', help: 'Leave as it is to use your computer\'s way.', type: text(20), default: 'system' },
  { key: 'formats.currency_sign', section: 'look', file: 'personal', label: 'Currency sign', help: 'Shown beside spending.', type: text(4), default: 'system' },
];

const AGENT_ROLES: [string, string][] = [
  ['small', 'small'],
  ['standard', 'standard'],
  ['large', 'large'],
  ['reviewer', 'for the Reviewer'],
];
for (const [id, name] of AGENT_ROLES) {
  DEFS.push(
    { key: `profiles.${id}.model`, section: 'agents', label: `Model for ${name} efforts`, help: 'The model this effort uses. Setup proposes one.', type: text(80), default: id === 'small' ? 'scripted-small' : 'scripted-large' },
    { key: `profiles.${id}.max_turns`, section: 'agents', label: `Most turns, ${name}`, help: 'A try stops after this many turns.', type: int(1, 1000), default: id === 'small' ? 150 : id === 'reviewer' ? 100 : 300, level: 'advanced' },
    { key: `profiles.${id}.timeout_minutes`, section: 'agents', label: `Most minutes, ${name}`, help: 'A try stops after this long.', type: int(1, 600, 'minutes'), default: id === 'small' ? 30 : id === 'reviewer' ? 20 : id === 'standard' ? 60 : 90, level: 'advanced' },
  );
}

const SECTIONS: ConfigSection[] = [
  { id: 'general', label: 'General', help: 'The name of this installation, its time zone, and starting at sign-in.', level: 'simple' },
  { id: 'folders', label: 'Folders', help: 'Where new projects go, and each project\'s folder.', level: 'simple' },
  { id: 'ai_provider', label: 'AI provider', help: 'The accounts that do the thinking.', level: 'simple' },
  { id: 'agents', label: 'Agents', help: 'What each worker does and the effort it uses.', level: 'simple' },
  { id: 'code_host', label: 'Code host', help: 'Where your projects live online, if they do.', level: 'simple' },
  { id: 'spending', label: 'Spending', help: 'How much may be spent, and what is kept for you.', level: 'simple' },
  { id: 'automation', label: 'Automation', help: 'Publish by itself or ask first, and new versions.', level: 'simple' },
  { id: 'workers', label: 'Workers', help: 'How much work happens at once, here and on other computers.', level: 'simple' },
  { id: 'look', label: 'Look', help: 'Colours, typefaces, size and how mandalia greets you.', level: 'simple' },
  { id: 'modules', label: 'Modules', help: 'Add-ons that bring their own pages.', level: 'simple' },
  { id: 'backups', label: 'Backups', help: 'Back up now, and restore.', level: 'simple' },
  { id: 'advanced', label: 'Advanced', help: 'Flags of this release, the raw settings and the record of changes.', level: 'advanced' },
  { id: 'about', label: 'About', help: 'Version, upgrades and how to remove mandalia.', level: 'simple' },
];

export function buildSchema(): ConfigSchema {
  const fields: ConfigField[] = DEFS.map((d) => ({
    key: d.key,
    section: d.section,
    file: d.file ?? 'config',
    label: d.label,
    help: d.help,
    type: d.type,
    default: d.default,
    level: d.level ?? 'simple',
    needs_restart: d.restart ?? false,
    dangerous: d.dangerous === undefined ? null : { consequence: d.dangerous },
    file_only: d.fileOnly === undefined ? null : { reason: d.fileOnly },
    readable: d.readable ?? true,
  }));
  return { schema_version: 1, sections: SECTIONS, fields };
}

export function defaultValues(schema: ConfigSchema): Record<string, ConfigValue> {
  const out: Record<string, ConfigValue> = {};
  for (const f of schema.fields) if (f.file !== 'personal' && f.readable) out[f.key] = f.default;
  return out;
}

/** Checks one value against its field; returns a problem message, or null. */
function checkValue(field: ConfigField, value: ConfigValue): string | null {
  const t = field.type;
  switch (t.kind) {
    case 'bool':
      return typeof value === 'boolean' ? null : 'Choose on or off.';
    case 'int':
      if (typeof value !== 'number' || !Number.isInteger(value)) return 'Use a whole number.';
      return value < t.min || value > t.max ? `Use a number from ${t.min} to ${t.max}.` : null;
    case 'number':
      if (typeof value !== 'number') return 'Use a number.';
      return value < t.min || value > t.max ? `Use a number from ${t.min} to ${t.max}.` : null;
    case 'text':
      if (typeof value !== 'string') return 'Use text.';
      return value.length > t.max_length ? `Use at most ${t.max_length} characters.` : null;
    case 'choice':
      return typeof value === 'string' && t.choices.some((c) => c.id === value) ? null : 'Choose one of the listed choices.';
    case 'list':
      return Array.isArray(value) ? null : 'Use a list.';
    case 'time':
      return typeof value === 'string' && (value === '' || /^([01]\d|2[0-3]):[0-5]\d$/.test(value)) ? null : 'Use a time such as 22:00.';
    case 'folder':
      return typeof value === 'string' && value !== '' ? null : 'Choose a folder.';
    case 'secret_ref':
      return 'This is set with its own field, not here.';
  }
}

export function validateChanges(schema: ConfigSchema, changes: Record<string, ConfigValue>, locked: Record<string, string>): Problem[] {
  const problems: Problem[] = [];
  for (const [key, value] of Object.entries(changes)) {
    const f = schema.fields.find((x) => x.key === key);
    if (f === undefined) problems.push({ key, message: 'There is no such setting.' });
    else if (f.file_only !== null) problems.push({ key, message: f.file_only.reason });
    else if (locked[key] !== undefined) problems.push({ key, message: `This is set outside the app. ${locked[key]}` });
    else {
      const m = checkValue(f, value);
      if (m !== null) problems.push({ key, message: m });
    }
  }
  return problems;
}
