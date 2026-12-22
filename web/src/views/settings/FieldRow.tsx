// One setting, drawn from its schema entry alone: the label, help, type and range, default, whether it needs a
// restart, whether it is dangerous, whether it is locked or file-only. A key added to the schema renders here with
// no code change. Settings of the person's own (personal file) apply at once; the rest wait for Save.
import { useEffect, useId, useState } from 'react';
import type { ReactNode } from 'react';
import type { ConfigField, ConfigValue, Personal, PersonalPatch } from '../../api/types.ts';
import { usePreferences } from '../../theme/preferences.tsx';
import type { ApiRequestError } from '../../api/errors.ts';
import { Button, Dialog, ErrorState, Field, FolderList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { normalise, useSettingsForm } from './form.tsx';
import { SecretControl } from './SecretControl.tsx';

// ---------------------------------------------------------------- personal values

function split(key: string): [string, string] {
  const i = key.indexOf('.');
  return [key.slice(0, i), key.slice(i + 1)];
}

function asValue(v: unknown): ConfigValue {
  if (typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean') return v;
  if (Array.isArray(v) && v.every((x) => typeof x === 'string')) return v;
  return null;
}

export function personalValue(p: Personal, key: string): ConfigValue {
  const [group, name] = split(key);
  const g = (p as unknown as Record<string, Record<string, unknown> | undefined>)[group];
  return asValue(g?.[name]);
}

export function personalPatch(key: string, value: ConfigValue): PersonalPatch {
  const [group, name] = split(key);
  return { [group]: { [name]: value } };
}

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

// ---------------------------------------------------------------- the row

interface ControlProps {
  field: ConfigField;
  value: ConfigValue;
  disabled: boolean;
  error: string | undefined;
  hint: ReactNode;
  onChange: (value: ConfigValue) => void;
  /** Called when the person leaves the control; personal settings are saved then. It may carry the value just chosen. */
  onCommit?: (value?: ConfigValue) => void;
}

function rangeText(field: ConfigField, t: ReturnType<typeof useWords>['t']): string | null {
  const ty = field.type;
  if (ty.kind !== 'int' && ty.kind !== 'number') return null;
  return ty.unit === null ? t('settings.range', { min: ty.min, max: ty.max }) : t('settings.range_unit', { min: ty.min, max: ty.max, unit: ty.unit });
}

function showValue(v: ConfigValue, field: ConfigField, t: ReturnType<typeof useWords>['t']): string {
  if (v === null || v === '') return t('settings.empty_value');
  if (typeof v === 'boolean') return v ? t('settings.yes') : t('settings.no');
  if (Array.isArray(v)) return v.length === 0 ? t('settings.empty_value') : v.join(', ');
  if (field.type.kind === 'choice') return field.type.choices.find((c) => c.id === v)?.label ?? String(v);
  return String(v);
}

function Radios({ field, value, disabled, error, hint, onChange }: ControlProps): React.JSX.Element {
  const name = useId();
  const choices = field.type.kind === 'choice' ? field.type.choices : [];
  return (
    <fieldset className="set-choice" disabled={disabled}>
      <legend className="ui-field__label">{field.label}</legend>
      <p className="ui-field__help">{field.help}</p>
      <div className="set-choice__list">
        {choices.map((c) => (
          <label key={c.id} className="set-radio">
            <input
              type="radio"
              name={name}
              value={c.id}
              checked={value === c.id}
              onChange={() => {
                onChange(c.id);
              }}
            />
            <span>{c.label}</span>
          </label>
        ))}
      </div>
      {hint}
      {error !== undefined && (
        <p className="ui-field__error" role="alert">
          {error}
        </p>
      )}
    </fieldset>
  );
}

function Check({ field, value, disabled, error, hint, onChange }: ControlProps): React.JSX.Element {
  return (
    <div className="set-check-row">
      <label className="set-check">
        <input
          type="checkbox"
          checked={value === true}
          disabled={disabled}
          onChange={(e) => {
            onChange(e.target.checked);
          }}
        />
        <span className="ui-field__label">{field.label}</span>
      </label>
      <p className="ui-field__help">{field.help}</p>
      {hint}
      {error !== undefined && (
        <p className="ui-field__error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

function ListControl({ field, value, disabled, error, hint, onChange, onCommit }: ControlProps): React.JSX.Element {
  const { t } = useWords();
  const items = Array.isArray(value) ? value : [];
  const [text, setText] = useState(items.join('\n'));
  const joined = items.join('\n');
  useEffect(() => {
    setText((current) => (current.split('\n').map((x) => x.trim()).filter(Boolean).join('\n') === joined ? current : joined));
  }, [joined]);
  return (
    <>
      <Field
        multiline
        label={field.label}
        help={
          <>
            {field.help} {t('settings.list_hint')}
          </>
        }
        error={error}
        disabled={disabled}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          onChange(
            e.target.value
              .split('\n')
              .map((x) => x.trim())
              .filter(Boolean),
          );
        }}
        onBlur={() => {
          onCommit?.();
        }}
      />
      {hint}
    </>
  );
}

function FolderControl({ field, value, disabled, error, hint, onChange, onCommit }: ControlProps): React.JSX.Element {
  const { t } = useWords();
  const [open, setOpen] = useState(false);
  const id = useId();
  const path = typeof value === 'string' ? value : '';
  return (
    <div className="ui-field">
      <span id={id} className="ui-field__label">
        {field.label}
      </span>
      <div className="set-folder">
        <span className="set-folder__path" aria-labelledby={id}>
          {path === '' ? t('settings.unset') : path}
        </span>
        {!disabled && (
          <Button
            variant="second"
            onClick={() => {
              setOpen(true);
            }}
          >
            {t('settings.choose_folder')}
          </Button>
        )}
      </div>
      <p className="ui-field__help">{field.help}</p>
      {hint}
      {error !== undefined && (
        <p className="ui-field__error" role="alert">
          {error}
        </p>
      )}
      {open && (
        <Dialog
          title={t('settings.folder_dialog')}
          onClose={() => {
            setOpen(false);
          }}
        >
          <FolderList
            start={path}
            onUse={(p) => {
              setOpen(false);
              onChange(p);
              onCommit?.(p);
            }}
            onCancel={() => {
              setOpen(false);
            }}
          />
        </Dialog>
      )}
    </div>
  );
}

function TextControl({ field, value, disabled, error, hint, onChange, onCommit }: ControlProps): React.JSX.Element {
  const numeric = field.type.kind === 'int' || field.type.kind === 'number';
  return (
    <>
      <Field
        label={field.label}
        help={field.help}
        error={error}
        disabled={disabled}
        inputMode={numeric ? 'decimal' : undefined}
        value={value === null ? '' : String(value)}
        onChange={(e) => {
          onChange(e.target.value);
        }}
        onBlur={() => {
          onCommit?.();
        }}
        mono={field.type.kind === 'time'}
      />
      {hint}
    </>
  );
}

function Control(props: ControlProps): React.JSX.Element {
  const kind = props.field.type.kind;
  switch (kind) {
    case 'bool':
      return <Check {...props} />;
    case 'choice':
      return <Radios {...props} />;
    case 'list':
      return <ListControl {...props} />;
    case 'folder':
      return <FolderControl {...props} />;
    case 'secret_ref':
      return <SecretControl field={props.field} />;
    case 'int':
    case 'number':
    case 'text':
    case 'time':
      return <TextControl {...props} />;
  }
}

/** The notes under a control: the usual value, the range, restart, danger, lock, file-only. */
function Notes({ field, locked, dirtyFromUsual }: { field: ConfigField; locked: string | undefined; dirtyFromUsual: boolean }): React.JSX.Element | null {
  const { t } = useWords();
  const range = rangeText(field, t);
  const showUsual = field.type.kind !== 'secret_ref' && field.file !== 'personal' && dirtyFromUsual;
  if (range === null && !showUsual && !field.needs_restart && field.dangerous === null && locked === undefined && field.file_only === null) return null;
  return (
    <div className="set-notes">
      {range !== null && <p className="set-note">{range}</p>}
      {showUsual && <p className="set-note">{t('settings.usual', { value: showValue(field.default, field, t) })}</p>}
      {field.needs_restart && <p className="set-note">{t('settings.restart_note')}</p>}
      {field.dangerous !== null && <p className="set-note set-note--care">{t('settings.dangerous_note', { consequence: field.dangerous.consequence })}</p>}
      {locked !== undefined && <p className="set-note">{t('settings.locked', { reason: locked })}</p>}
      {field.file_only !== null && <p className="set-note">{t('settings.file_only', { reason: field.file_only.reason })}</p>}
    </div>
  );
}

function ConfigRow({ field }: { field: ConfigField }): React.JSX.Element {
  const { t } = useWords();
  const form = useSettingsForm();
  const value = form.valueOf(field.key);
  const lockedReason = form.locked[field.key];
  const readOnly = field.file_only !== null || lockedReason !== undefined;
  const differs = JSON.stringify(normalise(field, value)) !== JSON.stringify(field.default);
  const hint = <Notes field={field} locked={lockedReason} dirtyFromUsual={differs} />;
  return (
    <div className="set-field" data-key={field.key}>
      <Control
        field={field}
        value={value}
        disabled={readOnly}
        error={form.problems[field.key]}
        hint={hint}
        onChange={(v) => {
          form.set(field.key, v);
        }}
      />
      {!readOnly && differs && field.type.kind !== 'secret_ref' && (
        <Button
          variant="text"
          onClick={() => {
            form.set(field.key, field.default);
          }}
        >
          {t('settings.use_usual')}
        </Button>
      )}
    </div>
  );
}

function PersonalRow({ field }: { field: ConfigField }): React.JSX.Element {
  const { personal, update } = usePreferences();
  const saved = personalValue(personal, field.key);
  const [bad, setBad] = useState<string | undefined>(undefined);
  const [failed, setFailed] = useState<{ error: ApiRequestError; patch: PersonalPatch; persist: boolean } | null>(null);
  // A time is typed a character at a time: what is typed stays on the screen until it is a whole, valid time.
  const [typed, setTyped] = useState<string | null>(null);
  const value = typed ?? saved;
  const { t } = useWords();
  const apply = (v: ConfigValue, persist: boolean): void => {
    if (field.type.kind === 'time' && typeof v === 'string') {
      setTyped(v);
      if (v !== '' && !TIME.test(v)) {
        // Not a whole time yet: say so only when the person leaves the field.
        if (persist) setBad(t('settings.time_bad'));
        return;
      }
      setTyped(null);
    }
    setBad(undefined);
    const patch = personalPatch(field.key, v);
    setFailed(null);
    void update(patch, { persist }).then((error) => {
      if (error !== null) setFailed({ error, patch, persist });
    });
  };
  const immediate = field.type.kind === 'choice' || field.type.kind === 'bool';
  const hint = <Notes field={field} locked={undefined} dirtyFromUsual={false} />;
  return (
    <div className="set-field" data-key={field.key}>
      <Control
        field={field}
        value={value}
        disabled={false}
        error={bad}
        hint={hint}
        onChange={(v) => {
          apply(v, immediate);
        }}
        onCommit={(chosen) => {
          if (!immediate) apply(chosen ?? value, true);
        }}
      />
      {failed !== null && (
        <ErrorState
          error={failed.error}
          onRetry={() => {
            setFailed(null);
            void update(failed.patch, { persist: failed.persist }).then((error) => {
              if (error !== null) setFailed({ ...failed, error });
            });
          }}
        />
      )}
    </div>
  );
}

export function FieldRow({ field }: { field: ConfigField }): React.JSX.Element {
  return field.file === 'personal' ? <PersonalRow field={field} /> : <ConfigRow field={field} />;
}
