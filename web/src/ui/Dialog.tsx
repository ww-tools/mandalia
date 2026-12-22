import { useEffect, useId, useRef } from 'react';
import type { KeyboardEvent, ReactNode } from 'react';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';

interface DialogProps {
  title: string;
  onClose: () => void;
  children: ReactNode;
  /** The buttons, as the caller wants them. */
  actions?: ReactNode;
}

const FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';

/** A modal box. Focus moves in, Tab stays inside, Escape closes, and focus goes back where it came from. */
export function Dialog({ title, onClose, children, actions }: DialogProps): React.JSX.Element {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const first = box.current?.querySelector<HTMLElement>('[data-autofocus]') ?? box.current?.querySelector<HTMLElement>(FOCUSABLE);
    first?.focus();
    return () => {
      before?.focus();
    };
  }, []);
  const onKey = (e: KeyboardEvent<HTMLDivElement>): void => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onClose();
      return;
    }
    if (e.key !== 'Tab') return;
    const items = [...(box.current?.querySelectorAll<HTMLElement>(FOCUSABLE) ?? [])];
    const firstEl = items[0];
    const lastEl = items[items.length - 1];
    if (firstEl === undefined || lastEl === undefined) return;
    if (e.shiftKey && document.activeElement === firstEl) {
      e.preventDefault();
      lastEl.focus();
    } else if (!e.shiftKey && document.activeElement === lastEl) {
      e.preventDefault();
      firstEl.focus();
    }
  };
  return (
    <div className="ui-dialog__veil">
      <div ref={box} role="dialog" aria-modal="true" aria-labelledby={`${id}-title`} className="ui-dialog" onKeyDown={onKey}>
        <h2 id={`${id}-title`} className="ui-dialog__title">
          {title}
        </h2>
        <div className="ui-dialog__body">{children}</div>
        {actions !== undefined && <div className="ui-dialog__actions">{actions}</div>}
      </div>
    </div>
  );
}

interface ConfirmDialogProps {
  title: string;
  /** Names what will be lost (U6). Required: a destructive action never asks without saying what it costs. */
  lose: string;
  confirmLabel: string;
  /** The safe button's label. */
  cancelLabel?: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** "Asks once": names what will be lost, with the safe choice first and focused. */
export function ConfirmDialog({ title, lose, confirmLabel, cancelLabel, onConfirm, onCancel }: ConfirmDialogProps): React.JSX.Element {
  const { t } = useWords();
  return (
    <Dialog
      title={title}
      onClose={onCancel}
      actions={
        <>
          <Button variant="main" data-autofocus="" onClick={onCancel}>
            {cancelLabel ?? t('ui.dialog.cancel')}
          </Button>
          <Button variant="second" onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <p>{lose}</p>
    </Dialog>
  );
}
