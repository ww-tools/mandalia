import { afterEach, describe, expect, test, vi } from 'vitest';
import { browserWorkers, MOST } from './workers.ts';

const GB = 1024 * 1024 * 1024;

afterEach(() => {
  vi.restoreAllMocks();
});

describe('how many browser tests run side by side', () => {
  test('a roomy container takes the most, a small or busy one fewer, and never none', () => {
    expect(browserWorkers({}, 24, 10 * GB)).toBe(MOST);
    expect(browserWorkers({}, 4, 10 * GB)).toBe(2);
    expect(browserWorkers({}, 24, 3 * GB)).toBe(2);
    expect(browserWorkers({}, 1, GB / 2)).toBe(1);
  });

  test("a container with a memory limit of its own is counted by it, not by the computer's free memory", () => {
    // What Node says in a container started with --memory 2g on a computer with much more free.
    vi.spyOn(process, 'availableMemory').mockReturnValue(2 * GB);
    expect(browserWorkers({}, 24)).toBe(1);
  });

  test('MANDALIA_BROWSER_WORKERS sets the number, and nonsense is refused', () => {
    expect(browserWorkers({ MANDALIA_BROWSER_WORKERS: '2' }, 24, 10 * GB)).toBe(2);
    expect(browserWorkers({ MANDALIA_BROWSER_WORKERS: '' }, 24, 10 * GB)).toBe(MOST);
    for (const bad of ['0', '-1', 'many', '2.5']) {
      expect(() => browserWorkers({ MANDALIA_BROWSER_WORKERS: bad }, 24, 10 * GB)).toThrow('MANDALIA_BROWSER_WORKERS');
    }
  });
});
