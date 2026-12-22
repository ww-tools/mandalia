import { useId, useRef, useState } from 'react';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';

interface MaskedFieldProps {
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
  const [busy, setBusy] = useState(false);
  // Two presses that come before the page is drawn again must still send once.
  const sending = useRef(false);
  const submit = async (): Promise<void> => {
    // The value stays in the field until it is sent: never in the page's state, and so in no attribute.
    const value = input.current?.value ?? '';
    if (value === '' || sending.current) return;
    sending.current = true;
    setBusy(true);
    if (input.current !== null) input.current.value = '';
    try {
      await onSave(value);
      setEditing(false);
    } catch {
      // the caller shows the error beside the field
    } finally {
      sending.current = false;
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
            aria-invalid={error === undefined ? undefined : true}
            aria-describedby={error === undefined ? undefined : `${id}-error`}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void submit();
              }
            }}
          />
          <Button
            variant="main"
            off={busy}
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
