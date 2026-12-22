// Test helper: makes one endpoint fail a number of times and then answer as usual, and keeps what was sent to it.
import { vi } from 'vitest';
import type { ApiClient } from '../api/client.ts';
import { ApiRequestError } from '../api/errors.ts';
import type { EndpointKey } from '../api/types.ts';

export function failing(client: ApiClient, key: EndpointKey, times = 1, code = 'server_error', status = 500): { sent: unknown[] } {
  const sent: unknown[] = [];
  const real = client.call.bind(client);
  let left = times;
  vi.spyOn(client, 'call').mockImplementation((called, ...rest) => {
    if (called !== key) return real(called, ...rest);
    sent.push(rest[0]);
    if (left <= 0) return real(called, ...rest);
    left -= 1;
    return Promise.reject(new ApiRequestError(status, { code, message: 'no' }));
  });
  return { sent };
}

/** Keeps one endpoint's next call waiting until `fail` is called, which makes it fail. Later calls answer as usual. */
export function held(client: ApiClient, key: EndpointKey): { fail: () => void } {
  const real = client.call.bind(client);
  let reject: ((e: unknown) => void) | null = null;
  let taken = false;
  vi.spyOn(client, 'call').mockImplementation((called, ...rest) => {
    if (called !== key || taken) return real(called, ...rest);
    taken = true;
    return new Promise((_resolve, no) => {
      reject = no;
    });
  });
  return {
    fail: () => reject?.(new ApiRequestError(500, { code: 'server_error', message: 'no' })),
  };
}
