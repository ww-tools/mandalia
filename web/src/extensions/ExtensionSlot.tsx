// Puts the custom elements that modules contribute into a slot (spec 05 section 2). Each element gets the host context
// as its `host` property and the attributes the slot's row of the table lists. An extension that cannot be loaded, or
// that throws while it is loading or drawing, is replaced by an error card naming the module. It never breaks the page.
import { useEffect, useRef, useState } from 'react';
import type { ModuleUiSlot } from '../api/types.ts';
import { Button } from '../ui/Button.tsx';
import { useWords } from '../words/index.ts';
import { useContributions, useExtensions } from './ExtensionProvider.tsx';
import type { Contribution } from './ExtensionProvider.tsx';
import type { MandaliaExtensionElement } from './host-context.ts';
import './extensions.css';

function messageOf(e: unknown): string {
  if (e instanceof Error) return e.message === '' ? e.name : e.message;
  return typeof e === 'string' ? e : 'It stopped without saying why.';
}

/** The error card: what happened, what it means, and a button that tries once more. */
export function ExtensionError({ name, message, onRetry }: { name: string; message: string; onRetry: () => void }): React.JSX.Element {
  const { t } = useWords();
  return (
    <section className="ext-error" role="alert">
      <h3 className="ext-error__title">{t('extensions.error.title', { name })}</h3>
      <p>{t('extensions.error.means')}</p>
      <Button variant="second" onClick={onRetry}>
        {t('extensions.error.fix')}
      </Button>
      <details className="ext-error__details">
        <summary>{t('extensions.error.details')}</summary>
        <p>{message}</p>
      </details>
    </section>
  );
}

/** True when an uncaught error came from the module's own file. */
function comesFrom(event: ErrorEvent, url: string): boolean {
  if (event.filename === url) return true;
  const stack = event.error instanceof Error ? (event.error.stack ?? '') : '';
  return stack.includes(url);
}

function ExtensionElement({ contribution, attributes }: { contribution: Contribution; attributes: Record<string, string> }): React.JSX.Element {
  const ext = useExtensions();
  const place = useRef<HTMLDivElement>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const attributeKey = JSON.stringify(attributes);
  const { url, element, moduleId } = contribution;

  useEffect(() => {
    const where = place.current;
    if (where === null) return undefined;
    if (!url.ok) {
      setFailure(url.message);
      return undefined;
    }
    setFailure(null);
    const href = url.href;
    let live = true;
    // Something thrown later (an event handler, a timer) that came from the module's file.
    const late = (event: ErrorEvent): void => {
      if (live && comesFrom(event, href)) setFailure(messageOf(event.error ?? event.message));
    };
    window.addEventListener('error', late);
    ext.loader
      .load(href, element)
      .then(() => {
        if (!live) return;
        let caught: string | null = null;
        // Errors thrown by the element's own callbacks are reported to the window while it is placed.
        const during = (event: ErrorEvent): void => {
          caught = messageOf(event.error ?? event.message);
          event.preventDefault();
        };
        window.addEventListener('error', during);
        try {
          const child = document.createElement(element) as MandaliaExtensionElement;
          for (const [name, value] of Object.entries(JSON.parse(attributeKey) as Record<string, string>)) child.setAttribute(name, value);
          child.host = ext.hostFor(moduleId);
          where.replaceChildren(child);
        } catch (e) {
          caught = messageOf(e);
        } finally {
          window.removeEventListener('error', during);
        }
        if (caught !== null) {
          where.replaceChildren();
          setFailure(caught);
        }
      })
      .catch((e: unknown) => {
        if (live) setFailure(messageOf(e));
      });
    return () => {
      live = false;
      window.removeEventListener('error', late);
      where.replaceChildren();
    };
  }, [ext, url, element, moduleId, attributeKey, attempt]);

  return (
    <>
      {failure !== null && (
        <ExtensionError
          name={contribution.moduleName}
          message={failure}
          onRetry={() => {
            if (url.ok) ext.loader.forget(url.href, element);
            setAttempt((n) => n + 1);
          }}
        />
      )}
      <div ref={place} className="ext-slot__element" hidden={failure !== null} />
    </>
  );
}

export interface ExtensionSlotProps {
  slot: ModuleUiSlot;
  /** The attributes the host sets in this slot (`ticket-id`, `project-id`, `run-id`), or none. */
  attributes?: Record<string, string>;
  /** Only this module's contribution (a page or a section the person opened). */
  moduleId?: string;
  /** Draw each contribution's label as a heading above it. */
  headings?: boolean;
}

/** Everything that modules put in `slot`, or nothing at all when there is none. */
export function ExtensionSlot({ slot, attributes = {}, moduleId, headings = false }: ExtensionSlotProps): React.JSX.Element | null {
  const all = useContributions(slot);
  const list = moduleId === undefined ? all : all.filter((c) => c.moduleId === moduleId);
  if (list.length === 0) return null;
  return (
    <div className="ext-slot" data-slot={slot}>
      {list.map((c) => (
        <section key={`${c.moduleId}:${c.element}`} className="ext-slot__item" data-module={c.moduleId} {...(headings ? { 'aria-label': c.label } : {})}>
          {headings && <h3 className="ext-slot__label">{c.label}</h3>}
          <ExtensionElement contribution={c} attributes={attributes} />
        </section>
      ))}
    </div>
  );
}
