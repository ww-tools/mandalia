import { useId, useRef, useState } from 'react';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';

export interface MaskedFieldProps {
  label: string;
  /** Whether a value is stored. The value itself is never available to the page. */
  isSet: boolean;
  /** Sends the new value. The page forgets it as soon as this settles. */
  onSave: (value: string) => Promise<void>;
  saveLabel: string;
  error?: string | undefined;
}

/** A write-only credential field: it can be set or replaced, never read back or revealed. */
export function MaskedField({ label, isSet, onSave, saveLabel, error }: MaskedFieldProps): React.JSX.Element {
  const { t } = useWords();
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const [editing, setEditing] = useState(!isSet);
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const submit = async (): Promise<void> => {
    if (value === '') return;
    setBusy(true);
    try {
      await onSave(value);
      setEditing(false);
    } catch {
      // the caller shows the error beside the field
    } finally {
      setValue('');
      if (input.current !== null) input.current.value = '';
      setBusy(false);
    }
  };
  return (
    <div className="ui-field ui-masked">
      <label htmlFor={id} className="ui-field__label">
        {label}
      </label>
      {editing ? (
        <div className="ui-masked__row">
          <input
            ref={input}
            id={id}
            type="password"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            className="ui-field__control"
            placeholder={t('ui.secret.paste')}
            value={value}
            aria-invalid={error === undefined ? undefined : true}
            aria-describedby={error === undefined ? undefined : `${id}-error`}
            onChange={(e) => {
              setValue(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void submit();
              }
            }}
          />
          <Button
            variant="main"
            aria-disabled={busy}
            onClick={() => {
              void submit();
            }}
          >
            {saveLabel}
          </Button>
          {isSet && (
            <Button
              variant="text"
              onClick={() => {
                setValue('');
                setEditing(false);
              }}
            >
              {t('ui.secret.cancel')}
            </Button>
          )}
        </div>
      ) : (
        <div className="ui-masked__row">
          <span id={id} className="ui-masked__state">
            {t('ui.secret.stored')}
          </span>
          <Button
            variant="second"
            onClick={() => {
              setEditing(true);
            }}
          >
            {t('ui.secret.replace')}
          </Button>
        </div>
      )}
      {error !== undefined && (
        <p id={`${id}-error`} className="ui-field__error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
