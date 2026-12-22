import { useWords } from '../words/index.ts';

export interface MeterProps {
  label: string;
  /** 0 to 100. Null when the provider does not say. */
  percent: number | null;
  /** When the allowance resets, already formatted. */
  resets?: string | null;
}

/** One line of the usage meter: a ruled bar, and the words that say the same thing. */
export function Meter({ label, percent, resets = null }: MeterProps): React.JSX.Element {
  const { t } = useWords();
  const p = percent === null ? null : Math.max(0, Math.min(100, Math.round(percent)));
  return (
    <div className="ui-meter">
      <span className="ui-meter__label">{label}</span>
      {p === null ? (
        <span className="ui-meter__words">{t('ui.meter.unknown')}</span>
      ) : (
        <>
          <span className="ui-meter__bar" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={p} aria-valuetext={t('ui.meter.used', { percent: p })}>
            <span className="ui-meter__fill" style={{ width: `${p}%` }} />
          </span>
          <span className="ui-meter__words">{t('ui.meter.used', { percent: p })}</span>
        </>
      )}
      {resets !== null && <span className="ui-meter__words">{t('ui.meter.resets', { when: resets })}</span>}
    </div>
  );
}
