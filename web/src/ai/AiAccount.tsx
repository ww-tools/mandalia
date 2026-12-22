// What is true of one connected account: whether it can still be used, and the models suggested for it.
import type { AccountState } from '../api/types.ts';
import { useFormat } from '../format/useFormat.ts';
import { Button } from '../ui/index.ts';
import { useWords } from '../words/index.ts';
import './ai.css';

const ROLES = ['small', 'standard', 'large', 'reviewer'] as const;

export function AiAccount({ account, onSignIn }: { account: Pick<AccountState, 'standing' | 'proposed' | 'models_checked'> & { mode?: AccountState['mode'] | undefined }; onSignIn?: (() => void) | undefined }): React.JSX.Element {
  const { t } = useWords();
  const format = useFormat();
  const { standing, proposed } = account;
  const key = account.mode === 'api_key';
  return (
    <div className="ai-account">
      {standing.state !== 'ok' && (
        <p className="ai-account__standing">
          {standing.state === 'refused'
            ? t(key ? 'ai.standing.key_refused' : 'ai.standing.refused', { reason: standing.reason })
            : t(key ? 'ai.standing.key_ending' : 'ai.standing.ending', { date: format.date(standing.ends_at) })}
        </p>
      )}
      {standing.state !== 'ok' && onSignIn !== undefined && (
        <Button variant="second" onClick={onSignIn}>
          {t('ai.standing.again')}
        </Button>
      )}
      {proposed === null ? (
        <p>{t('ai.models.none')}</p>
      ) : (
        <>
          <p className="ai-account__title">{t('ai.models.title')}</p>
          <ul className="ai-account__models">
            {ROLES.map((role) => (
              <li key={role}>{t(`ai.models.${role}`, { model: proposed[role] })}</li>
            ))}
          </ul>
          {!account.models_checked && <p className="ui-field__help">{t('ai.models.unchecked')}</p>}
        </>
      )}
    </div>
  );
}
