// What the person has typed on a page, held above the page so that going Back and forward again loses nothing.
// Never used for a secret: a credential is read from its field, sent once and forgotten.
import { useCallback, useState } from 'react';
import type { Controller } from './controller.ts';

export function useDraft<T>(ctl: Controller, key: string, init: () => T): [T, (next: T) => void] {
  const [value, setValue] = useState<T>(() => {
    const kept = ctl.drafts.get(key);
    return kept === undefined ? init() : (kept as T);
  });
  const set = useCallback(
    (next: T): void => {
      ctl.drafts.set(key, next);
      setValue(next);
    },
    [ctl.drafts, key],
  );
  return [value, set];
}
