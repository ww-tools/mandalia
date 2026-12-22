// The one sentence and Your requests: five columns of two-line entries on ruled lines (spec 14 section 4).
// A column shows as many entries as fit and then "n more"; it never shrinks an entry (rule 2).
import { useState } from 'react';
import type { BoardColumn, Id, TicketSummary } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { Button, EmptyState, Entry, RuledList } from '../../ui/index.ts';
import { tn, useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { COLUMNS, groupByColumn, lowerFirst } from './data.ts';
import type { Grouped } from './data.ts';
import { useFit } from './useFit.ts';

const COLUMN_WORD: Record<BoardColumn, WordKey> = {
  asked: 'home.col.asked',
  building: 'home.col.building',
  checking: 'home.col.checking',
  ready_for_you: 'home.col.ready_for_you',
  done_today: 'home.col.done_today',
};

/** "Four are being built, two are being checked and six are waiting. Five were finished today." */
export function Sentence({ grouped }: { grouped: Grouped }): React.JSX.Element {
  const { t } = useWords();
  const parts: string[] = [];
  const building = grouped.building.length;
  const checking = grouped.checking.length;
  const waiting = grouped.asked.length;
  if (building > 0) parts.push(tn('home.sentence.building', building));
  if (checking > 0) parts.push(tn('home.sentence.checking', checking));
  if (waiting > 0) parts.push(tn('home.sentence.waiting', waiting));
  const lowered = parts.map((p, i) => (i === 0 ? p : lowerFirst(p)));
  let work: string;
  const [a, b, c] = lowered;
  if (a !== undefined && b !== undefined && c !== undefined) work = t('home.sentence.triple', { a, b, c });
  else if (a !== undefined && b !== undefined) work = t('home.sentence.pair', { a, b });
  else if (a !== undefined) work = t('home.sentence.single', { a });
  else work = t('home.sentence.none');
  const done = grouped.done_today.length;
  const finished = done > 0 ? ` ${tn('home.sentence.done', done)}` : '';
  return (
    <div className="home-sentence">
      <h2 className="home-sentence__title">{t('home.board.title')}</h2>
      <p className="home-sentence__text">
        {work}
        {finished}
      </p>
    </div>
  );
}

interface ColumnProps {
  column: BoardColumn;
  tickets: readonly TicketSummary[];
  selected: Id | null;
  onSelect: (id: Id | null) => void;
  limit?: { busy: number; total: number } | null;
  now: Date;
}

function Column({ column, tickets, selected, onSelect, limit = null, now }: ColumnProps): React.JSX.Element {
  const { t, tk } = useWords();
  const fmt = useFormat();
  const navigate = useNavigate();
  const [expanded, setExpanded] = useState(false);
  const { ref, fit } = useFit(tickets.length, expanded);
  const cut = expanded ? tickets.length : Math.min(fit, tickets.length);
  const visible = tickets.slice(0, cut);
  const hidden = tickets.length - visible.length;
  const heading = tk(COLUMN_WORD[column]);
  const quiet = column === 'done_today';

  const toggle = (id: Id): void => {
    onSelect(selected === id ? null : id);
  };

  return (
    <div className={`home-col home-col--${column}`}>
      <h3 className="home-col__title">
        <span>{heading}</span>
        <span className="home-col__count">{limit === null ? tickets.length : t('home.col.building_count', { n: limit.busy, limit: limit.total })}</span>
      </h3>
      <div ref={ref} className={`home-col__list${expanded ? ' home-col__list--open' : ''}`}>
        <RuledList label={heading} quiet={quiet}>
          {visible.map((tk) => {
            const isSelected = selected === tk.id;
            if (quiet) {
              return (
                <li key={tk.id} className="home-done">
                  <button
                    type="button"
                    className="home-done__button"
                    aria-pressed={isSelected}
                    onClick={() => {
                      toggle(tk.id);
                    }}
                  >
                    <span>{tk.title}</span>
                    {tk.published_at !== null && <span className="home-done__time">{fmt.time(tk.published_at)}</span>}
                  </button>
                  {isSelected && (
                    <Button
                      variant="text"
                      onClick={() => {
                        navigate(`/requests/${tk.id}`);
                      }}
                    >
                      {t('home.entry.show_change')}
                    </Button>
                  )}
                </li>
              );
            }
            const state = tk.waiting_on_you === null ? null : tk.waiting_on_you === 'stuck' ? 'stuck' : 'needs_you';
            const who = tk.who !== null && tk.who.kind === 'role' ? tk.who.name : null;
            const since = fmt.since(tk.since, now);
            let detail: string;
            if (tk.note !== null) detail = t('home.entry.note', { project: tk.project_name, note: tk.note });
            else if (state !== null) detail = tk.project_name;
            else if (who !== null) detail = t('home.entry.by', { project: tk.project_name, who, since });
            else detail = t('home.entry.by_nowho', { project: tk.project_name, since });
            return (
              <Entry
                key={tk.id}
                title={tk.title}
                detail={detail}
                state={state}
                selected={isSelected}
                onClick={() => {
                  toggle(tk.id);
                }}
              >
                {isSelected && (
                  <Button
                    variant="text"
                    onClick={() => {
                      navigate(`/requests/${tk.id}`);
                    }}
                  >
                    {t('home.entry.show_change')}
                  </Button>
                )}
              </Entry>
            );
          })}
        </RuledList>
        {(hidden > 0 || expanded) && tickets.length > 0 && (
          <div className="home-col__more">
            <Button
              variant="text"
              aria-expanded={expanded}
              onClick={() => {
                setExpanded(!expanded);
              }}
            >
              {expanded ? t('home.col.fewer') : t('home.col.more', { n: hidden })}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

export interface BoardProps {
  tickets: readonly TicketSummary[];
  selected: Id | null;
  onSelect: (id: Id | null) => void;
  workers: { busy: number; total: number } | null;
  /** The kernel's clock, so "12 min" is counted from the same time the kernel uses. */
  now: Date;
  /** Moves focus into the ask box (the empty board points at it). */
  onWrite: () => void;
}

export function Board({ tickets, selected, onSelect, workers, now, onWrite }: BoardProps): React.JSX.Element {
  const { t } = useWords();
  const grouped = groupByColumn(tickets);
  const none = COLUMNS.every((c) => grouped[c].length === 0);
  if (none) {
    return (
      <section className="home-board home-board--empty" aria-label={t('home.board.region')}>
        <EmptyState sentence={`${t('home.empty.title')} ${t('home.empty.body')}`} action={{ label: t('home.empty.button'), onClick: onWrite }} />
      </section>
    );
  }
  return (
    <>
      <Sentence grouped={grouped} />
      <section className="home-board" aria-label={t('home.board.region')}>
        {COLUMNS.map((c) => (
          <Column key={c} column={c} tickets={grouped[c]} selected={selected} onSelect={onSelect} limit={c === 'building' ? workers : null} now={now} />
        ))}
      </section>
    </>
  );
}
