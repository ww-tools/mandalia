// The part of a project's saved setup that Settings edits: reading it, writing it back, and keeping the rest.
// enforces: U6 (nothing is lost by saving: every line it does not edit is kept)
import { describe, expect, it } from 'vitest';
import { parseManifest, sameModel, writeManifest } from './manifest.ts';

const TEXT = `schema = 1
key = "SITE"

[[checks]]
name = "Tests"
command = "npm test"

[[checks]]
name = "Lint"
command = "npm run lint"
enabled = false

[services.preview]
route = "/preview"
note = """
[not a header]
second line
"""

[agents]
notes = "Be kind.\\nNever touch the logo."
`;

describe('parseManifest', () => {
  it('reads the checks, whether each is on, and the notes', () => {
    const { model } = parseManifest(TEXT);
    expect(model.checks).toEqual([
      { name: 'Tests', command: 'npm test', enabled: true, extra: '' },
      { name: 'Lint', command: 'npm run lint', enabled: false, extra: '' },
    ]);
    expect(model.notes).toBe('Be kind.\nNever touch the logo.');
  });
  it('keeps every other line, including a multi-line string that looks like a header', () => {
    const { rest } = parseManifest(TEXT);
    expect(rest).toContain('key = "SITE"');
    expect(rest).toContain('[services.preview]');
    expect(rest).toContain('[not a header]');
    expect(rest).not.toContain('[[checks]]');
    expect(rest).not.toContain('[agents]');
  });
  it('reads a text with none of them', () => {
    expect(parseManifest('schema = 1\n').model).toEqual({ checks: [], notes: '', agentsExtra: '' });
  });
});

describe('writeManifest', () => {
  it('writes what it read, so a save of an unchanged form changes nothing that matters', () => {
    const first = parseManifest(TEXT);
    const again = parseManifest(writeManifest(first.rest, first.model));
    expect(sameModel(again.model, first.model)).toBe(true);
    expect(again.rest).toBe(first.rest);
  });
  it('escapes quotes and new lines in a command and in the notes', () => {
    const text = writeManifest('', { checks: [{ name: 'Say "hi"', command: 'echo "a\\b"', enabled: true, extra: '' }], notes: 'line one\nline "two"', agentsExtra: '' });
    const { model } = parseManifest(text);
    expect(model.checks[0]).toEqual({ name: 'Say "hi"', command: 'echo "a\\b"', enabled: true, extra: '' });
    expect(model.notes).toBe('line one\nline "two"');
  });
  it('keeps the other keys, comments and sub-tables of a check and of the agents block', () => {
    const text = `[[checks]]
name = "Tests"
command = "npm test"
timeout = 300
# slow on first run
[checks.env]
CI = "1"

[agents]
notes = "Hi."
model = "careful"
`;
    const first = parseManifest(text);
    expect(first.model.checks[0]?.extra).toContain('timeout = 300');
    expect(first.model.checks[0]?.extra).toContain('[checks.env]');
    expect(first.model.agentsExtra).toBe('model = "careful"');
    const written = writeManifest(first.rest, { ...first.model, notes: 'Changed.' });
    expect(written).toContain('timeout = 300');
    expect(written).toContain('# slow on first run');
    expect(written).toContain('CI = "1"');
    expect(written).toContain('model = "careful"');
    expect(written).toContain('notes = "Changed."');
    expect(parseManifest(written).model.checks[0]?.name).toBe('Tests');
  });
  it('leaves out the notes block when there are none', () => {
    expect(writeManifest('schema = 1', { checks: [], notes: '  ', agentsExtra: '' })).toBe('schema = 1\n');
  });
});
