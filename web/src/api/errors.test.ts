// enforces: U4 (every error says what happened and what it means, and has a fix where one exists)
import { describe, expect, it } from 'vitest';
import { ERROR_CODES } from './types.ts';
import { ApiRequestError, describeError, ERROR_TEXT, missingErrorText, toApiError } from './errors.ts';

describe('error text', () => {
  it('exists, in three parts, for every error code', () => {
    expect(missingErrorText()).toEqual([]);
    for (const code of ERROR_CODES) {
      const v = describeError(code);
      expect(v.code).toBe(code);
      expect(v.happened).not.toBe('');
      expect(v.means).not.toBe('');
      if (v.fix !== null) expect(v.fix.label).not.toBe('');
    }
  });

  it('fails the check when a code has no text', () => {
    const without: Record<string, (typeof ERROR_TEXT)[keyof typeof ERROR_TEXT] | undefined> = { ...ERROR_TEXT };
    delete without['paused'];
    expect(missingErrorText(ERROR_CODES, without)).toEqual(['paused']);
    expect(missingErrorText([...ERROR_CODES, 'brand_new_code'])).toEqual(['brand_new_code']);
  });

  it('fails the check when text points at a word that is not in the table', () => {
    const broken = { ...ERROR_TEXT, paused: { happened: 'error.nope.happened', means: 'error.nope.means', fix: null } } as unknown as typeof ERROR_TEXT;
    expect(missingErrorText(ERROR_CODES, broken)).toEqual(['paused']);
  });

  it('shows a code the interface does not know as an unknown error', () => {
    const e = new ApiRequestError(500, { code: 'something_new', message: 'x' });
    expect(e.code).toBe('unknown_error');
    expect(e.serverCode).toBe('something_new');
    expect(describeError(e.serverCode).code).toBe('unknown_error');
  });

  it('turns anything thrown into an ApiRequestError', () => {
    expect(toApiError(new Error('boom')).message).toBe('boom');
    expect(toApiError('text').code).toBe('unknown_error');
  });
});
