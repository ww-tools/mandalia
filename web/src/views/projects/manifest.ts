// Reads and writes the parts of a project's saved setup that its Settings page edits: the checks and the notes
// for agents. Everything else in the text is kept exactly as it was. The text format is the contract's
// `GET /projects/{id}/manifest` text; see contract-requests/projects.md for the shape assumed here.

export interface CheckEntry {
  name: string;
  command: string;
  enabled: boolean;
  /** Lines of this check that the page does not edit (other keys, comments, sub-tables), kept as they were. */
  extra: string;
}

export interface ManifestModel {
  checks: CheckEntry[];
  notes: string;
  /** Lines of the agents block other than the notes, kept as they were. */
  agentsExtra: string;
}

const HEADER = /^\s*(\[\[?)\s*([A-Za-z0-9_.-]+)\s*\]\]?\s*(?:#.*)?$/;
const KEY_VALUE = /^\s*([A-Za-z0-9_-]+)\s*=\s*([\s\S]*)$/;
const BASIC_STRING = /^"((?:[^"\\]|\\.)*)"/;

function countTriple(line: string): number {
  return line.split('"""').length - 1;
}

function unquote(raw: string): string {
  try {
    return JSON.parse(`"${raw}"`) as string;
  } catch {
    return raw;
  }
}

type Scalar = string | boolean | null;

function scalar(raw: string): Scalar {
  const text = raw.trim();
  const m = BASIC_STRING.exec(text);
  if (m !== null) return unquote(m[1] ?? '');
  if (text.startsWith('true')) return true;
  if (text.startsWith('false')) return false;
  return null;
}

/**
 * Splits the text into the model and the rest. The rest is the text without the `[[checks]]` blocks and the
 * `[agents]` block, so that writing the model back keeps every other line.
 */
export function parseManifest(text: string): { model: ManifestModel; rest: string } {
  const lines = text.split(/\r?\n/);
  const rest: string[] = [];
  const checks: CheckEntry[] = [];
  let notes = '';
  const agentsExtra: string[] = [];
  const extras = new Map<CheckEntry, string[]>();
  // after a sub-table header inside a check or the agents block, every line belongs to that block's extra lines
  let sub = false;
  let mode: 'rest' | 'check' | 'agents' = 'rest';
  let current: CheckEntry | null = null;
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? '';
    i += 1;
    const header = HEADER.exec(line);
    if (header !== null) {
      const name = header[2] ?? '';
      if (header[1] === '[[' && name === 'checks') {
        current = { name: '', command: '', enabled: true, extra: '' };
        checks.push(current);
        extras.set(current, []);
        mode = 'check';
        sub = false;
        continue;
      }
      if (header[1] === '[' && name === 'agents') {
        current = null;
        mode = 'agents';
        sub = false;
        continue;
      }
      if (header[1] === '[' && mode === 'check' && current !== null && name.startsWith('checks.')) {
        extras.get(current)?.push(line);
        sub = true;
        continue;
      }
      if (header[1] === '[' && mode === 'agents' && name.startsWith('agents.')) {
        agentsExtra.push(line);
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
    if (countTriple(line) % 2 === 1) {
      while (i < lines.length) {
        const more = lines[i] ?? '';
        i += 1;
        whole += `\n${more}`;
        if (countTriple(more) % 2 === 1) break;
      }
    }
    if (mode === 'rest') {
      rest.push(whole);
      continue;
    }
    if (sub) {
      if (mode === 'check' && current !== null) extras.get(current)?.push(whole);
      else agentsExtra.push(whole);
      continue;
    }
    const kv = KEY_VALUE.exec(whole);
    const keep = (): void => {
      if (whole.trim() === '') return;
      if (mode === 'check' && current !== null) extras.get(current)?.push(whole);
      else if (mode === 'agents') agentsExtra.push(whole);
    };
    if (kv === null) {
      keep();
      continue;
    }
    const key = kv[1] ?? '';
    const raw = kv[2] ?? '';
    let value: Scalar;
    if (raw.startsWith('"""')) {
      const body = raw.slice(3);
      const end = body.lastIndexOf('"""');
      value = (end >= 0 ? body.slice(0, end) : body).replace(/^\r?\n/, '');
    } else {
      value = scalar(raw);
    }
    if (mode === 'check' && current !== null) {
      if (key === 'name' && typeof value === 'string') current.name = value;
      else if (key === 'command' && typeof value === 'string') current.command = value;
      else if (key === 'enabled' && typeof value === 'boolean') current.enabled = value;
      else keep();
    } else if (mode === 'agents' && key === 'notes' && typeof value === 'string') {
      notes = value;
    } else {
      keep();
    }
  }
  for (const c of checks) c.extra = (extras.get(c) ?? []).join('\n');
  return { model: { checks, notes, agentsExtra: agentsExtra.join('\n') }, rest: rest.join('\n') };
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
    const lines = ['[[checks]]', `name = ${quote(c.name)}`, `command = ${quote(c.command)}`];
    if (!c.enabled) lines.push('enabled = false');
    if (c.extra.trim() !== '') lines.push(c.extra);
    parts.push(lines.join('\n'));
  }
  const agents: string[] = [];
  if (model.notes.trim() !== '') agents.push(`notes = ${quote(model.notes)}`);
  if (model.agentsExtra.trim() !== '') agents.push(model.agentsExtra);
  if (agents.length > 0) parts.push(`[agents]\n${agents.join('\n')}`);
  return `${parts.join('\n\n')}\n`;
}

export function sameModel(a: ManifestModel, b: ManifestModel): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
