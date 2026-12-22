import { useId } from 'react';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';

interface ChoiceOptionView {
  id: string;
  label: string;
  /** What happens if this is chosen; read out with the button. */
  effect?: string;
  recommended?: boolean;
  /** Listed with its effect, and cannot be picked. */
  disabled?: boolean;
}

interface ChoiceProps {
  /** Names the group for assistive technology, usually the question. */
  label: string;
  options: readonly ChoiceOptionView[];
  onPick: (id: string) => void;
  /** "If you do nothing, <default> on <date>." */
  ifNothing?: { label: string; on: string } | null;
  /** Buttons in a column share one width. */
  stacked?: boolean;
  onNeed?: boolean;
  /** For a choice that stays on screen: the one picked (null: none yet). */
  chosen?: string | null;
}

/** A question answered with buttons (U5): the recommended one is a main button and says so in words. */
export function Choice({ label, options, onPick, ifNothing = null, stacked = false, onNeed = false, chosen }: ChoiceProps): React.JSX.Element {
  const { t } = useWords();
  const uid = useId();
  return (
    <div role="group" aria-label={label} className={`ui-choice${stacked ? ' ui-choice--stacked' : ''}`}>
      <div className="ui-choice__buttons">
        {options.map((o) => (
          <div key={o.id} className="ui-choice__option">
            <Button
              variant={o.recommended === true ? 'main' : 'second'}
              onNeed={onNeed}
              block={stacked}
              off={o.disabled}
              aria-pressed={chosen === undefined ? undefined : chosen === o.id}
              aria-describedby={o.effect === undefined ? undefined : `${uid}-effect-${o.id}`}
              onClick={() => {
                onPick(o.id);
              }}
            >
              {o.label}
            </Button>
            {o.recommended === true && <span className="ui-choice__mark">{t('ui.choice.recommended')}</span>}
            {o.effect !== undefined && (
              <span id={`${uid}-effect-${o.id}`} className="ui-choice__effect">
                {o.effect}
              </span>
            )}
          </div>
        ))}
      </div>
      {ifNothing !== null && (
        <p className="ui-choice__nothing">{t('ui.choice.if_nothing', { default: ifNothing.label, date: ifNothing.on })}</p>
      )}
    </div>
  );
}
