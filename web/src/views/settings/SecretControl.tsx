// A credential field: write-only. It can be set, replaced, tested and removed, and its value is never on the page.
import { useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { describeError, toApiError } from '../../api/errors.ts';
import { useAction } from '../../api/hooks.ts';
import type { ConfigField, SecretInfo } from '../../api/types.ts';
import { useFormat } from '../../format/useFormat.ts';
import { StateSign } from '../../signs/index.tsx';
import { Button, ConfirmDialog, ErrorState, Loading, MaskedField } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSecrets } from './secrets.tsx';

function Stored({ field, secret }: { field: ConfigField; secret: SecretInfo | undefined }): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const api = useApi();
  const { reload } = useSecrets();
  const [saveError, setSaveError] = useState<string | undefined>(undefined);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const test = useAction((c, name: string) => c.call('POST /secrets/{name}/test', { params: { name } }));
  const remove = useAction((c, name: string) => c.call('DELETE /secrets/{name}', { params: { name } }));
  const isSet = secret?.set === true;
  const tested = secret?.last_tested ?? null;
  let last: { ok: boolean; message: string } | null = null;
  if (test.action.state === 'done') last = { ok: test.action.result.ok, message: test.action.result.message };
  else if (tested !== null) last = { ok: tested.ok, message: tested.message };
  const revoke = secret?.revoke_hint ?? null;

  return (
    <div className="set-secret" data-secret={field.key}>
      <MaskedField
        key={isSet ? 'set' : 'unset'}
        label={field.label}
        isSet={isSet}
        saveLabel={t('settings.secret.save')}
        error={saveError}
        onSave={async (value) => {
          setSaveError(undefined);
          try {
            // The value goes straight to the kernel as plain text and is never kept by the page.
            await api.call('PUT /secrets/{name}', { params: { name: field.key }, body: value });
            test.reset();
            // A "remove" that failed earlier must not remove the value just stored.
            remove.reset();
            reload();
          } catch (e) {
            const view = describeError(toApiError(e).serverCode);
            setSaveError(`${view.happened} ${view.means}`);
            throw e;
          }
        }}
      />
      {last !== null && (
        <p className="set-result" role="status">
          <StateSign kind={last.ok ? 'ok' : 'stuck'} />
          <span>{last.ok ? t('settings.secret.works', { message: last.message }) : t('settings.secret.fails', { message: last.message })}</span>
        </p>
      )}
      {!isSet && remove.action.state === 'done' && (
        <p className="set-result" role="status">
          <StateSign kind="ok" />
          <span>{t('settings.secret.removed')}</span>
        </p>
      )}
      {isSet && last === null && <p className="set-note">{t('settings.secret.never_tested')}</p>}
      {tested !== null && test.action.state !== 'done' && <p className="set-note">{t('settings.secret.last', { when: fmt.since(tested.at) })}</p>}
      {secret?.expires_at != null && <p className="set-note">{t('settings.secret.expires', { when: fmt.date(secret.expires_at) })}</p>}
      {test.action.state === 'failed' && (
        <ErrorState
          error={test.action.error}
          onRetry={() => {
            void test.run(field.key).then(reload);
          }}
        />
      )}
      {remove.action.state === 'failed' && (
        <ErrorState
          error={remove.action.error}
          onRetry={() => {
            void remove.run(field.key).then(reload);
          }}
        />
      )}
      {isSet && (
        <div className="set-actions">
          <Button
            variant="second"
            onClick={() => {
              void test.run(field.key).then(reload);
            }}
          >
            {test.action.state === 'running' ? t('settings.secret.testing') : t('settings.secret.test')}
          </Button>
          <Button
            variant="text"
            onClick={() => {
              remove.reset();
              setConfirmRemove(true);
            }}
          >
            {t('settings.secret.remove')}
          </Button>
        </div>
      )}
      {confirmRemove && (
        <ConfirmDialog
          title={t('settings.secret.remove_title', { label: field.label })}
          lose={revoke === null ? t('settings.secret.remove_lose') : `${t('settings.secret.remove_lose')} ${t('settings.secret.revoke', { page: revoke.page, menu: revoke.menu_path })}`}
          confirmLabel={t('settings.secret.remove_confirm')}
          cancelLabel={t('settings.secret.keep')}
          onCancel={() => {
            setConfirmRemove(false);
          }}
          onConfirm={() => {
            setConfirmRemove(false);
            void remove.run(field.key).then(reload);
          }}
        />
      )}
    </div>
  );
}

export function SecretControl({ field }: { field: ConfigField }): React.JSX.Element {
  const { secrets, reload } = useSecrets();
  if (secrets.state === 'loading') return <Loading />;
  if (secrets.state === 'error') return <ErrorState error={secrets.error} onRetry={reload} />;
  return <Stored field={field} secret={secrets.data.find((s) => s.name === field.key)} />;
}
