// Reads and writes the parts of a project's saved setup that its Settings page edits: the checks and the notes
// for agents. Everything else in the text is kept exactly as it was. The text format is the contract's
// `GET /projects/{id}/manifest` text; see contract-requests/projects.md for the shape assumed here.

export interface CheckEntry {
  /** The gate's `id`. */
  name: string;
  /** The gate's `run`. */
  command: string;
  /** `fast`, `full` or `merge`; the page keeps it, and a new check is `full`. */
  stage: string;
  /** Lines of this check that the page does not edit (other keys, comments, sub-tables), kept as they were. */
  extra: string;
}

export interface ManifestModel {
  checks: CheckEntry[];
  /** `[brief] notes`: the file in the project whose text is added to every brief. */
  notes: string;
  /** Lines of the brief block other than the notes, kept as they were. */
  briefExtra: string;
}

const HEADER = /^\s*(\[\[?)\s*([A-Za-z0-9_.-]+)\s*\]\]?\s*(?:#.*)?$/;
const KEY_VALUE = /^\s*([A-Za-z0-9_-]+)\s*=\s*([\s\S]*)$/;
const BASIC_STRING = /^"((?:[^"\\]|\\.)*)"/;

const LITERAL_STRING = /^'([^']*)'/;
const TRIPLE = /"""|'''/g;

/** The three-quote mark that is still open after this line, or null. */
function openMark(line: string, open: string | null): string | null {
  let mark = open;
  for (const found of line.match(TRIPLE) ?? []) {
    if (mark === null) mark = found;
    else if (mark === found) mark = null;
  }
  return mark;
}

function unquote(raw: string): string {
  try {
    return JSON.parse(`"${raw}"`) as string;
  } catch {
    return raw;
  }
}

type Scalar = string | null;

function scalar(raw: string): Scalar {
  const text = raw.trim();
  const m = BASIC_STRING.exec(text);
  if (m !== null) return unquote(m[1] ?? '');
  return LITERAL_STRING.exec(text)?.[1] ?? null;
}

/**
 * Splits the text into the model and the rest. The rest is the text without the `[[gate]]` blocks and the
 * `[brief]` block, so that writing the model back keeps every other line.
 */
export function parseManifest(text: string): { model: ManifestModel; rest: string } {
  const lines = text.split(/\r?\n/);
  const rest: string[] = [];
  const checks: CheckEntry[] = [];
  let notes = '';
  const briefExtra: string[] = [];
  const extras = new Map<CheckEntry, string[]>();
  // after a sub-table header inside a check or the brief block, every line belongs to that block's extra lines
  let sub = false;
  let mode: 'rest' | 'check' | 'brief' = 'rest';
  let current: CheckEntry | null = null;
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? '';
    i += 1;
    const header = HEADER.exec(line);
    if (header !== null) {
      const name = header[2] ?? '';
      if (header[1] === '[[' && name === 'gate') {
        current = { name: '', command: '', stage: 'full', extra: '' };
        checks.push(current);
        extras.set(current, []);
        mode = 'check';
        sub = false;
        continue;
      }
      if (header[1] === '[' && name === 'brief') {
        current = null;
        mode = 'brief';
        sub = false;
        continue;
      }
      if (header[1] === '[' && mode === 'check' && current !== null && name.startsWith('gate.')) {
        extras.get(current)?.push(line);
        sub = true;
        continue;
      }
      if (header[1] === '[' && mode === 'brief' && name.startsWith('brief.')) {
        briefExtra.push(line);
        sub = true;
        continue;
      }
      sub = false;
      current = null;
      mode = 'rest';
      rest.push(line);
      continue;
    }
    // a multi-line string: gather its lines whole, so a line inside it is never mistaken for a header
    let whole = line;
    let open = openMark(line, null);
    while (open !== null && i < lines.length) {
      const more = lines[i] ?? '';
      i += 1;
      whole += `\n${more}`;
      open = openMark(more, open);
    }
    if (mode === 'rest') {
      rest.push(whole);
      continue;
    }
    if (sub) {
      if (mode === 'check' && current !== null) extras.get(current)?.push(whole);
      else briefExtra.push(whole);
      continue;
    }
    const kv = KEY_VALUE.exec(whole);
    const keep = (): void => {
      if (whole.trim() === '') return;
      if (mode === 'check' && current !== null) extras.get(current)?.push(whole);
      else if (mode === 'brief') briefExtra.push(whole);
    };
    if (kv === null) {
      keep();
      continue;
    }
    const key = kv[1] ?? '';
    const raw = kv[2] ?? '';
    let value: Scalar;
    const mark = raw.startsWith('"""') ? '"""' : raw.startsWith("'''") ? "'''" : null;
    if (mark !== null) {
      const body = raw.slice(3);
      const end = body.lastIndexOf(mark);
      value = (end >= 0 ? body.slice(0, end) : body).replace(/^\r?\n/, '');
    } else {
      value = scalar(raw);
    }
    if (mode === 'check' && current !== null) {
      if (key === 'id' && typeof value === 'string') current.name = value;
      else if (key === 'run' && typeof value === 'string') current.command = value;
      else if (key === 'stage' && typeof value === 'string') current.stage = value;
      else keep();
    } else if (mode === 'brief' && key === 'notes' && typeof value === 'string') {
      notes = value;
    } else {
      keep();
    }
  }
  for (const c of checks) c.extra = (extras.get(c) ?? []).join('\n');
  return { model: { checks, notes, briefExtra: briefExtra.join('\n') }, rest: rest.join('\n') };
}

function quote(value: string): string {
  return JSON.stringify(value);
}

/** The text with the model's checks and notes written after everything else. */
export function writeManifest(rest: string, model: ManifestModel): string {
  const parts: string[] = [];
  const kept = rest.trim();
  if (kept !== '') parts.push(kept);
  for (const c of model.checks) {
    const lines = ['[[gate]]', `id = ${quote(c.name)}`, `stage = ${quote(c.stage)}`, `run = ${quote(c.command)}`];
    if (c.extra.trim() !== '') lines.push(c.extra);
    parts.push(lines.join('\n'));
  }
  const brief: string[] = [];
  if (model.notes.trim() !== '') brief.push(`notes = ${quote(model.notes.trim())}`);
  if (model.briefExtra.trim() !== '') brief.push(model.briefExtra);
  if (brief.length > 0) parts.push(`[brief]\n${brief.join('\n')}`);
  return `${parts.join('\n\n')}\n`;
}

/** A name as the kernel takes it for a check's id: small letters, digits and dashes. */
export function checkId(name: string): string {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+/, '')
    .slice(0, 64)
    .replace(/-+$/, '');
}

export function sameModel(a: ManifestModel, b: ManifestModel): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
