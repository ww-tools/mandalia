// The configuration form: the schema, the values read, the draft the person is editing, and saving exactly as
// spec 11-app section 5 "Saving" says: send only what changed, with the version read; problems come back against
// their keys and nothing is written; a stale version is refused and the person is offered a reload.
import { createContext, useCallback, useContext, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useStatus } from '../../app/status.tsx';
import { useApi } from '../../api/context.tsx';
import { toApiError } from '../../api/errors.ts';
import type { ApiRequestError } from '../../api/errors.ts';
import type { ConfigField, ConfigSchema, ConfigValue, ConfigValues, Problem } from '../../api/types.ts';

type SaveState =
  | { state: 'idle' }
  | { state: 'saving' }
  | { state: 'saved'; restart: boolean }
  | { state: 'invalid'; problems: Problem[] }
  | { state: 'failed'; error: ApiRequestError };

const NUMBER = /^\s*-?\d+(\.\d+)?\s*$/;

/** What the kernel is sent: a number typed as text becomes a number; anything else stays as typed. */
export function normalise(field: ConfigField, value: ConfigValue): ConfigValue {
  const kind = field.type.kind;
  if ((kind === 'int' || kind === 'number') && typeof value === 'string' && NUMBER.test(value)) return Number(value);
  return value;
}

function same(a: ConfigValue, b: ConfigValue): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

interface SettingsForm {
  schema: ConfigSchema;
  version: number;
  fingerprint: string;
  values: Record<string, ConfigValue>;
  locked: Record<string, string>;
  /** The value to show: the draft if the person changed it, else what is saved. */
  valueOf: (key: string) => ConfigValue;
  savedValueOf: (key: string) => ConfigValue;
  fieldOf: (key: string) => ConfigField | undefined;
  set: (key: string, value: ConfigValue) => void;
  isDirty: (key: string) => boolean;
  dirtyKeys: string[];
  discard: () => void;
  /** There are discarded changes that can still be brought back. */
  canUndoDiscard: boolean;
  undoDiscard: () => void;
  problems: Record<string, string>;
  saveState: SaveState;
  /** Keys that changed and need a restart, from the last save. */
  restartKeys: string[];
  /** The dangerous changes waiting for the person's yes. */
  confirming: { label: string; consequence: string }[] | null;
  save: () => void;
  confirmSave: () => void;
  cancelConfirm: () => void;
  reload: () => Promise<void>;
  /** Replaces what was read (after a restore). */
  adopt: (values: ConfigValues) => void;
  clearRestart: () => void;
}

const FormContext = createContext<SettingsForm | null>(null);

export function useSettingsForm(): SettingsForm {
  const v = useContext(FormContext);
  if (v === null) throw new Error('useSettingsForm needs a SettingsFormProvider above it');
  return v;
}

export function SettingsFormProvider({ schema, initial, children }: { schema: ConfigSchema; initial: ConfigValues; children: ReactNode }): React.JSX.Element {
  const api = useApi();
  const { refresh } = useStatus();
  const [read, setRead] = useState<ConfigValues>(initial);
  const [draft, setDraft] = useState<Record<string, ConfigValue>>({});
  const [saveState, setSaveState] = useState<SaveState>({ state: 'idle' });
  // What "Discard" put away, until the person edits, saves or leaves Settings.
  const [discarded, setDiscarded] = useState<Record<string, ConfigValue> | null>(null);
  const [restartKeys, setRestartKeys] = useState<string[]>([]);
  const sending = useRef(false);
  const [confirming, setConfirming] = useState<{ label: string; consequence: string }[] | null>(null);

  const fieldOf = useCallback((key: string) => schema.fields.find((f) => f.key === key), [schema]);
  const savedValueOf = useCallback(
    (key: string): ConfigValue => {
      const v = read.values[key];
      if (v !== undefined) return v;
      return fieldOf(key)?.default ?? null;
    },
    [read, fieldOf],
  );
  // `in`, not `??`: a draft of null (clearing an optional setting) is a real draft.
  const valueOf = useCallback((key: string): ConfigValue => (key in draft ? (draft[key] ?? null) : savedValueOf(key)), [draft, savedValueOf]);

  const set = useCallback(
    (key: string, value: ConfigValue) => {
      const field = fieldOf(key);
      setDiscarded(null);
      setDraft((prev) => {
        const others = Object.fromEntries(Object.entries(prev).filter(([k]) => k !== key));
        if (field !== undefined && same(normalise(field, value), savedValueOf(key))) return others;
        return { ...others, [key]: value };
      });
      setSaveState((s) => (s.state === 'invalid' || s.state === 'saved' || s.state === 'failed' ? { state: 'idle' } : s));
    },
    [fieldOf, savedValueOf],
  );

  const dirtyKeys = useMemo(() => Object.keys(draft), [draft]);
  const isDirty = useCallback((key: string) => key in draft, [draft]);

  const send = useCallback(async (): Promise<void> => {
    const changes: Record<string, ConfigValue> = {};
    for (const [key, value] of Object.entries(draft)) {
      const field = fieldOf(key);
      changes[key] = field === undefined ? value : normalise(field, value);
    }
    if (Object.keys(changes).length === 0 || sending.current) return;
    sending.current = true;
    setSaveState({ state: 'saving' });
    try {
      const res = await api.call('PATCH /config', { body: { version: read.version, changes } });
      setDiscarded(null);
      setRead({ version: res.version, values: res.values, locked: res.locked, fingerprint: res.fingerprint });
      // Only what was sent is forgotten: a change typed while the save was running stays.
      const sent = draft;
      setDraft((prev) => Object.fromEntries(Object.entries(prev).filter(([k, v]) => !(k in sent && same(v, sent[k] ?? null)))));
      setRestartKeys(res.restart_needed);
      setSaveState({ state: 'saved', restart: res.restart_needed.length > 0 });
      refresh();
    } catch (e) {
      const err = toApiError(e);
      if (err.code === 'validation_failed' && err.problems.length > 0) setSaveState({ state: 'invalid', problems: err.problems });
      else setSaveState({ state: 'failed', error: err });
    } finally {
      sending.current = false;
    }
  }, [api, draft, fieldOf, read.version, refresh]);

  const save = useCallback(() => {
    if (sending.current) return;
    // Asks once for a dangerous setting, and only when it moves away from its usual value.
    const risky: { label: string; consequence: string }[] = [];
    for (const [key, value] of Object.entries(draft)) {
      const field = fieldOf(key);
      if (field !== undefined && field.dangerous !== null && !same(normalise(field, value), field.default)) {
        risky.push({ label: field.label, consequence: field.dangerous.consequence });
      }
    }
    if (risky.length > 0) {
      setConfirming(risky);
      return;
    }
    void send();
  }, [draft, fieldOf, send]);

  const confirmSave = useCallback(() => {
    setConfirming(null);
    void send();
  }, [send]);
  const cancelConfirm = useCallback(() => {
    setConfirming(null);
  }, []);

  const reload = useCallback(async (): Promise<void> => {
    try {
      const fresh = await api.call('GET /config');
      setRead(fresh);
      setSaveState({ state: 'idle' });
    } catch (e) {
      setSaveState({ state: 'failed', error: toApiError(e) });
    }
  }, [api]);

  const adopt = useCallback((values: ConfigValues) => {
    setRead(values);
    setDraft({});
    setDiscarded(null);
    setSaveState({ state: 'idle' });
  }, []);

  const problems = useMemo(() => {
    const out: Record<string, string> = {};
    if (saveState.state === 'invalid') for (const p of saveState.problems) out[p.key] = p.message;
    return out;
  }, [saveState]);

  const value: SettingsForm = {
    schema,
    version: read.version,
    fingerprint: read.fingerprint,
    values: read.values,
    locked: read.locked,
    valueOf,
    savedValueOf,
    fieldOf,
    set,
    isDirty,
    dirtyKeys,
    discard: () => {
      if (dirtyKeys.length > 0) setDiscarded(draft);
      setDraft({});
      setSaveState({ state: 'idle' });
    },
    canUndoDiscard: discarded !== null,
    undoDiscard: () => {
      if (discarded !== null) setDraft(discarded);
      setDiscarded(null);
    },
    problems,
    saveState,
    restartKeys,
    confirming,
    save,
    confirmSave,
    cancelConfirm,
    reload,
    adopt,
    clearRestart: () => {
      setRestartKeys([]);
    },
  };
  return <FormContext.Provider value={value}>{children}</FormContext.Provider>;
}
