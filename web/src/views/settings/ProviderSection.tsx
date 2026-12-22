// AI provider and Code host: the accounts that are connected, the credentials (write-only), adding another, and the
// model each effort uses. The credential fields are generated from the schema like every other field.
import { useEffect, useId, useRef, useState } from 'react';
import { useResource } from '../../api/hooks.ts';
import type { AuthMode, ConfigField, SetupState } from '../../api/types.ts';
import { AiAccount } from '../../ai/AiAccount.tsx';
import { Button, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { AddAccount } from './AddAccount.tsx';
import type { AccountKind } from './AddAccount.tsx';
import { useSettingsForm } from './form.tsx';
import { SectionFields } from './SectionFields.tsx';
import { useSecrets } from './secrets.tsx';

type Account = SetupState['accounts'][number];

function AccountEntry({ account, onSignIn }: { account: Account; onSignIn: () => void }): React.JSX.Element {
  const { t, tk } = useWords();
  const probe = account.probe;
  return (
    <Entry title={account.provider} detail={tk(`settings.accounts.mode.${account.mode satisfies AuthMode}`)}>
      {probe !== null && (
        <div className="set-facts">
          {probe.identity !== null && <p>{t('settings.accounts.identity', { identity: probe.identity })}</p>}
          {probe.models.length > 0 ? <p>{t('settings.accounts.models', { models: probe.models.join(', ') })}</p> : account.models_checked && <p>{t('settings.accounts.no_models')}</p>}
          <p>{tk(`settings.accounts.meter.${probe.meter}`)}</p>
          {probe.missing.length > 0 && <p>{t('settings.accounts.missing', { list: probe.missing.join(', ') })}</p>}
          <p>{probe.ok ? t('settings.accounts.probe_ok') : t('settings.accounts.probe_bad', { message: probe.message })}</p>
        </div>
      )}
      <AiAccount account={account} onSignIn={account.mode === 'subscription' ? onSignIn : undefined} />
    </Entry>
  );
}

function ModelSelect({ field, models }: { field: ConfigField; models: string[] }): React.JSX.Element {
  const { t } = useWords();
  const form = useSettingsForm();
  const id = useId();
  const current = typeof form.valueOf(field.key) === 'string' ? String(form.valueOf(field.key)) : '';
  const options = models.includes(current) || current === '' ? models : [current, ...models];
  const locked = form.locked[field.key] !== undefined;
  return (
    <div className="ui-field">
      <label htmlFor={id} className="ui-field__label">
        {field.label}
      </label>
      <select
        id={id}
        className="ui-field__control"
        value={current}
        disabled={locked}
        onChange={(e) => {
          form.set(field.key, e.target.value);
        }}
      >
        {options.map((m) => (
          <option key={m} value={m}>
            {models.includes(m) ? m : t('settings.models.current', { model: m })}
          </option>
        ))}
      </select>
      {form.problems[field.key] !== undefined && (
        <p className="ui-field__error" role="alert">
          {form.problems[field.key]}
        </p>
      )}
    </div>
  );
}

function Models({ accounts }: { accounts: Account[] }): React.JSX.Element | null {
  const { t } = useWords();
  const form = useSettingsForm();
  const fields = form.schema.fields.filter((f) => /^profiles\.[^.]+\.model$/.test(f.key));
  if (fields.length === 0) return null;
  const proposed: Partial<Record<string, string>> = accounts.find((a) => a.proposed !== null)?.proposed ?? {};
  const models = [...new Set([...accounts.flatMap((a) => a.probe?.models ?? []), ...Object.values(proposed).filter((m) => m !== undefined)])];
  return (
    <section className="set-block" aria-labelledby="set-models">
      <h3 id="set-models">{t('settings.models.title')}</h3>
      {models.length === 0 ? (
        <p>{t('settings.models.none')}</p>
      ) : (
        <>
          <p>{t('settings.models.intro')}</p>
          {fields.map((f) => (
            <ModelSelect key={f.key} field={f} models={models} />
          ))}
          {Object.keys(proposed).length > 0 && (
            <>
              <p className="set-note">{t('settings.models.suggest_note')}</p>
              <Button
                variant="second"
                onClick={() => {
                  for (const f of fields) {
                    const model = proposed[f.key.split('.')[1] ?? ''];
                    if (model !== undefined) form.set(f.key, model);
                  }
                }}
              >
                {t('settings.models.suggest')}
              </Button>
            </>
          )}
        </>
      )}
    </section>
  );
}

export function ProviderSection({ kind }: { kind: AccountKind }): React.JSX.Element {
  const { t } = useWords();
  const { secrets } = useSecrets();
  const { resource, reload } = useResource((c, signal) => c.call('GET /setup', { signal }), [], { refreshOn: ['setup.', 'secret.'] });
  // Null while nothing is being added; `again` names the account to sign in again.
  const [adding, setAdding] = useState<{ again?: { option: string; account: string } } | null>(null);
  const [added, setAdded] = useState(false);
  // The button that opened the dialog may be gone once there is an account: the keyboard goes to what happened.
  const result = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (added) result.current?.focus();
  }, [added]);
  const section = kind === 'runtime' ? 'ai_provider' : 'code_host';

  // One look that fails must not take away the dialog, and with it a sign-in half way.
  const last = useRef<SetupState | null>(null);
  if (resource.state === 'ready') last.current = resource.data;
  const data = last.current;

  let body: React.JSX.Element;
  let accounts: Account[] = [];
  if (data === null) body = resource.state === 'error' ? <ErrorState error={resource.error} onRetry={reload} /> : <Loading />;
  else {
    accounts = kind === 'runtime' ? data.accounts : [];
    const hostConnected = secrets.state === 'ready' && secrets.data.some((s) => s.name.startsWith('forge.') && s.set);
    const empty = kind === 'runtime' ? accounts.length === 0 : !hostConnected;
    body = empty ? (
      <EmptyState
        sentence={kind === 'runtime' ? t('settings.accounts.empty_ai') : t('settings.accounts.empty_host')}
        action={{
          label: kind === 'runtime' ? t('settings.accounts.add_ai') : t('settings.accounts.add_host'),
          onClick: () => {
            setAdded(false);
            setAdding({});
          },
        }}
      />
    ) : (
      <>
        {kind === 'runtime' && (
          <RuledList label={t('settings.accounts.title')}>
            {accounts.map((a) => (
              <AccountEntry
                key={a.id}
                account={a}
                onSignIn={() => {
                  setAdding({ again: { option: a.option, account: a.id } });
                }}
              />
            ))}
          </RuledList>
        )}
        <div className="set-actions">
          <Button
            variant="second"
            onClick={() => {
              setAdded(false);
              setAdding({});
            }}
          >
            {t('settings.accounts.add_another')}
          </Button>
        </div>
      </>
    );
  }

  return (
    <>
      {kind === 'forge' && <p className="set-note">{t('settings.accounts.host_local')}</p>}
      {data !== null && resource.state === 'error' && <ErrorState error={resource.error} onRetry={reload} />}
      {body}
      {added && (
        <p className="set-result" role="status" tabIndex={-1} ref={result}>
          {t('settings.add.done')}
        </p>
      )}
      <SectionFields section={section} />
      {kind === 'runtime' && <Models accounts={accounts} />}
      {adding !== null && data !== null && (
        <AddAccount
          kind={kind}
          setup={data}
          reading={resource.state === 'loading' || (resource.state === 'ready' && resource.reloading)}
          refresh={reload}
          again={adding.again}
          onClose={() => {
            setAdding(null);
          }}
          onDone={() => {
            setAdding(null);
            setAdded(true);
            reload();
          }}
        />
      )}
    </>
  );
}
