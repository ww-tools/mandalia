// The shared reader of the checks: it tries a passing failure again, and never reads "could not look" as "nothing".
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { listFiles, readText, readTextIfThere, retried, someOf } from './read.ts';

const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'read-test-'));
const at = (name) => path.join(scratch, name);
fs.writeFileSync(at('plain'), 'x');
fs.mkdirSync(at('empty'));
afterAll(() => fs.rmSync(scratch, { recursive: true, force: true }));

function failing(code, times) {
  let asked = 0;
  const read = () => {
    asked += 1;
    if (asked <= times) throw Object.assign(new Error(code), { code });
    return asked;
  };
  return { read, asked: () => asked };
}

describe('a read that fails', () => {
  it('for a passing reason is tried again until it works', () => {
    for (const code of ['ENOMEM', 'EINTR', 'EAGAIN']) expect(retried(failing(code, 2).read)).toBe(3);
  });

  it('for good is thrown after a few tries, any other at once', () => {
    const stays = failing('ENOMEM', 99);
    expect(() => retried(stays.read)).toThrow('ENOMEM');
    expect(stays.asked()).toBe(5);
    const denied = failing('EACCES', 99);
    expect(() => retried(denied.read)).toThrow('EACCES');
    expect(denied.asked()).toBe(1);
  });

  it('names the path, for a folder and for a file that cannot be read', () => {
    expect(() => listFiles(at('plain'))).toThrow(/ENOTDIR.*plain/);
    expect(() => readText(at('empty'))).toThrow('EISDIR');
    expect(() => readTextIfThere(at('empty'))).toThrow('EISDIR');
    expect(() => readTextIfThere(at('plain/below'))).toThrow(/ENOTDIR.*below/);
  });

  it('is absent only for "not found", and only where that is asked', () => {
    expect(readTextIfThere(at('gone'))).toBeNull();
    expect(() => readText(at('gone'))).toThrow(/ENOENT.*gone/);
    expect(() => listFiles(at('gone'))).toThrow(/ENOENT.*gone/);
  });
});

describe('nothing to look at', () => {
  it('fails, for an empty tree and an empty list', () => {
    expect(() => listFiles(at('empty'))).toThrow('nothing was checked');
    expect(() => someOf([], 'word', 'table')).toThrow('table: no word found');
  });

  it('includes a link that leads nowhere', () => {
    fs.mkdirSync(at('linked'));
    fs.symlinkSync(at('gone'), at('linked/dangling'));
    expect(() => listFiles(at('linked'))).toThrow(/ENOENT.*dangling/);
  });
});
