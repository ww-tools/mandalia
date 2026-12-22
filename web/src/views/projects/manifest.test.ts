// The part of a project's saved setup that Settings edits: reading it, writing it back, and keeping the rest.
// enforces: U6 (nothing is lost by saving: every line it does not edit is kept)
import { describe, expect, it } from 'vitest';
import { checkId, parseManifest, sameModel, writeManifest } from './manifest.ts';

const TEXT = `schema = 1
key = "SITE"

[[gate]]
id = "tests"
stage = "full"
run = "npm test"

[[gate]]
id = "lint"
stage = "fast"
run = "npm run lint"

[services.preview]
route = "/preview"
note = """
[not a header]
second line
"""

[brief]
notes = "docs/notes.md"
`;

describe('parseManifest', () => {
  it('reads the checks in the kernel format, and the notes file', () => {
    const { model } = parseManifest(TEXT);
    expect(model.checks).toEqual([
      { name: 'tests', command: 'npm test', stage: 'full', extra: '' },
      { name: 'lint', command: 'npm run lint', stage: 'fast', extra: '' },
    ]);
    expect(model.notes).toBe('docs/notes.md');
  });
  it('keeps every other line, including a multi-line string that looks like a header', () => {
    const { rest } = parseManifest(TEXT);
    expect(rest).toContain('key = "SITE"');
    expect(rest).toContain('[services.preview]');
    expect(rest).toContain('[not a header]');
    expect(rest).not.toContain('[[gate]]');
    expect(rest).not.toContain('[brief]');
  });
  it('reads a text with none of them', () => {
    expect(parseManifest('schema = 1\n').model).toEqual({ checks: [], notes: '', briefExtra: '' });
  });
});

describe('writeManifest', () => {
  it('writes what it read, so a save of an unchanged form changes nothing that matters', () => {
    const first = parseManifest(TEXT);
    const written = writeManifest(first.rest, first.model);
    const again = parseManifest(written);
    expect(sameModel(again.model, first.model)).toBe(true);
    expect(again.rest).toBe(first.rest);
    expect(written).toContain('[[gate]]\nid = "tests"\nstage = "full"\nrun = "npm test"');
  });
  it('escapes quotes and new lines in a command and in the notes', () => {
    const text = writeManifest('', { checks: [{ name: 'say', command: 'echo "a\\b"', stage: 'full', extra: '' }], notes: 'a "b"', briefExtra: '' });
    const { model } = parseManifest(text);
    expect(model.checks[0]).toEqual({ name: 'say', command: 'echo "a\\b"', stage: 'full', extra: '' });
    expect(model.notes).toBe('a "b"');
  });
  it('keeps the other keys, comments and sub-tables of a check and of the brief block', () => {
    const text = `[[gate]]
id = "tests"
run = "npm test"
timeout_minutes = 5
# slow on first run
[gate.more]
CI = "1"

[brief]
notes = "a"
other = "x"
`;
    const first = parseManifest(text);
    expect(first.model.checks[0]?.extra).toContain('timeout_minutes = 5');
    expect(first.model.checks[0]?.extra).toContain('[gate.more]');
    expect(first.model.briefExtra).toBe('other = "x"');
    const written = writeManifest(first.rest, { ...first.model, notes: 'changed' });
    expect(written).toContain('# slow on first run');
    expect(written).toContain('CI = "1"');
    expect(written).toContain('other = "x"');
    expect(written).toContain('notes = "changed"');
    expect(parseManifest(written).model.checks[0]?.name).toBe('tests');
  });
  it('leaves out the brief block when there is nothing in it', () => {
    expect(writeManifest('schema = 1', { checks: [], notes: '  ', briefExtra: '' })).toBe('schema = 1\n');
  });
});

describe('checkId', () => {
  it('makes a name the kernel takes', () => {
    expect(checkId(' Type check! ')).toBe('type-check');
    expect(checkId('??')).toBe('');
  });
});

// Added by the review of this piece.
describe('text written the other ways TOML allows', () => {
  it('reads single-quoted names and commands, so that saving never writes a key twice', () => {
    const { model, rest } = parseManifest("[[gate]]\nid = 'tests'\nstage = 'fast'\nrun = 'npm test -- \"a\\b\"'\n\n[brief]\nnotes = 'docs/a.md'\n");
    expect(model.checks).toEqual([{ name: 'tests', command: 'npm test -- "a\\b"', stage: 'fast', extra: '' }]);
    expect(model.notes).toBe('docs/a.md');
    expect(writeManifest(rest, model).match(/^run =/gm)).toHaveLength(1);
  });
  it('does not take a line inside a three-quoted literal string for a header', () => {
    const { model, rest } = parseManifest("[[gate]]\nid = \"a\"\nrun = '''\necho one\n[[gate]]\n'''\n");
    expect(model.checks).toEqual([{ name: 'a', command: 'echo one\n[[gate]]\n', stage: 'full', extra: '' }]);
    expect(rest.trim()).toBe('');
  });
  it('keeps a check name within what the kernel takes', () => {
    const id = checkId(`${'a'.repeat(63)} more words`);
    expect(id).toBe('a'.repeat(63));
    expect(checkId('b'.repeat(200))).toHaveLength(64);
  });
});
