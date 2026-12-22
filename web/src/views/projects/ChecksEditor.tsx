// The list of a project's checks as the person can change it: a name and how it runs, add and remove. Used by the
// project's Settings and by the proposal of a new project.
import { useRef, useState } from 'react';
import { Button, Field } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { checkId } from './manifest.ts';
import type { CheckEntry } from './manifest.ts';

function twice(checks: readonly CheckEntry[], i: number): boolean {
  const id = checkId(checks[i]?.name ?? '');
  return id !== '' && checks.findIndex((c) => checkId(c.name) === id) !== i;
}

/** Whether something keeps these checks from being saved. */
export function checksProblem(checks: readonly CheckEntry[]): boolean {
  return checks.some((c, i) => checkId(c.name) === '' || c.command.trim() === '' || twice(checks, i));
}

/** The checks as they are saved. */
export function cleanChecks(checks: readonly CheckEntry[]): CheckEntry[] {
  return checks.map((c) => ({ ...c, name: checkId(c.name), command: c.command.trim() }));
}

interface ChecksEditorProps {
  checks: readonly CheckEntry[];
  /** The person pressed save: show what is missing. */
  tried: boolean;
  onChange: (checks: CheckEntry[]) => void;
}

export function ChecksEditor({ checks, tried, onChange }: ChecksEditorProps): React.JSX.Element {
  const { t } = useWords();
  const [openAt, setOpenAt] = useState<number | null>(null);
  const addArea = useRef<HTMLDivElement>(null);
  // The three usual checks by their plain words; any other by its own name.
  const shownName = (name: string): string => {
    const id = checkId(name);
    if (id === '') return t('projects.set.check.new');
    if (id === 'tests' || id === 'lint' || id === 'types') return t(`projects.proposal.kind.${id}`);
    return name.charAt(0).toUpperCase() + name.slice(1);
  };
  const set = (i: number, change: Partial<CheckEntry>): void => {
    onChange(checks.map((c, at) => (at === i ? { ...c, ...change } : c)));
  };
  const nameError = (i: number, name: string): string | undefined => {
    if (!tried) return undefined;
    if (checkId(name) === '') return t('projects.set.check.needed');
    return twice(checks, i) ? t('projects.set.check.twice') : undefined;
  };
  return (
    <>
      {checks.length === 0 && <p>{t('projects.set.checks.none')}</p>}
      <ul className="ui-ruled">
        {checks.map((c, i) => {
          const shown = shownName(c.name);
          return (
            <li key={i} className="projects__check">
              <span>{shown}</span>
              <details
                open={openAt === i || (tried && (nameError(i, c.name) !== undefined || c.command.trim() === ''))}
                onToggle={(e) => {
                  const isOpen = e.currentTarget.open;
                  setOpenAt((at) => (isOpen ? i : at === i ? null : at));
                }}
              >
                <summary>{t('projects.set.check.details')}</summary>
                <Field
                  label={t('projects.set.check.name')}
                  value={c.name}
                  autoComplete="off"
                  error={nameError(i, c.name)}
                  onChange={(e) => {
                    set(i, { name: e.target.value });
                  }}
                />
                <Field
                  label={t('projects.set.check.command')}
                  value={c.command}
                  mono
                  autoComplete="off"
                  spellCheck={false}
                  error={tried && c.command.trim() === '' ? t('projects.set.check.needed') : undefined}
                  onChange={(e) => {
                    set(i, { command: e.target.value });
                  }}
                />
                <Button
                  variant="text"
                  onClick={() => {
                    onChange(checks.filter((_, at) => at !== i));
                    setOpenAt(null);
                    // the button just pressed is gone with its check
                    addArea.current?.querySelector('button')?.focus();
                  }}
                >
                  {t('projects.set.check.remove', { name: shown })}
                </Button>
              </details>
            </li>
          );
        })}
      </ul>
      <div ref={addArea} className="projects__actions">
        <Button
          variant="second"
          onClick={() => {
            onChange([...checks, { name: '', command: '', stage: 'full', extra: '' }]);
            setOpenAt(checks.length);
          }}
        >
          {t('projects.set.check.add')}
        </Button>
      </div>
    </>
  );
}
