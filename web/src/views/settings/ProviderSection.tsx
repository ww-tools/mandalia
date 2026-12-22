// AI provider and Code host: the accounts that are connected, the credentials (write-only), adding another, and the
// model each effort uses. The credential fields are generated from the schema like every other field.
import { useId, useState } from 'react';
import { useResource } from '../../api/hooks.ts';
import type { AuthMode, ConfigField, SetupState } from '../../api/types.ts';
import { Button, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { AddAccount } from './AddAccount.tsx';
import type { AccountKind } from './AddAccount.tsx';
import { useSettingsForm } from './form.tsx';
import { SectionFields } from './SectionFields.tsx';
import { useSecrets } from './secrets.tsx';

type Account = SetupState['accounts'][number];

function AccountEntry({ account }: { account: Account }): React.JSX.Element {
  const { t, tk } = useWords();
  const probe = account.probe;
  return (
    <Entry title={account.provider} detail={tk(`settings.accounts.mode.${account.mode satisfies AuthMode}`)}>
      {probe !== null && (
        <div className="set-facts">
          {probe.identity !== null && <p>{t('settings.accounts.identity', { identity: probe.identity })}</p>}
          <p>{probe.models.length > 0 ? t('settings.accounts.models', { models: probe.models.join(', ') }) : t('settings.accounts.no_models')}</p>
          <p>{tk(`settings.accounts.meter.${probe.meter}`)}</p>
          {probe.missing.length > 0 && <p>{t('settings.accounts.missing', { list: probe.missing.join(', ') })}</p>}
          <p>{probe.ok ? t('settings.accounts.probe_ok') : t('settings.accounts.probe_bad', { message: probe.message })}</p>
        </div>
      )}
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
  const models = [...new Set(accounts.flatMap((a) => a.probe?.models ?? []))];
  const small = models[0];
  const large = models[models.length - 1];
  return (
    <section className="set-block" aria-labelledby="set-models">
      <h3 id="set-models">{t('settings.models.title')}</h3>
      {models.length === 0 || small === undefined || large === undefined ? (
        <p>{t('settings.models.none')}</p>
      ) : (
        <>
          <p>{t('settings.models.intro')}</p>
          {fields.map((f) => (
            <ModelSelect key={f.key} field={f} models={models} />
          ))}
          <p className="set-note">{t('settings.models.suggest_note')}</p>
          <Button
            variant="second"
            onClick={() => {
              for (const f of fields) form.set(f.key, f.key.split('.')[1] === 'small' ? small : large);
            }}
          >
            {t('settings.models.suggest')}
          </Button>
        </>
      )}
    </section>
  );
}

export function ProviderSection({ kind }: { kind: AccountKind }): React.JSX.Element {
  const { t } = useWords();
  const { secrets } = useSecrets();
  const { resource, reload } = useResource((c, signal) => c.call('GET /setup', { signal }), [], { refreshOn: ['setup.', 'secret.'] });
  const [adding, setAdding] = useState(false);
  const [added, setAdded] = useState(false);
  const section = kind === 'runtime' ? 'ai_provider' : 'code_host';

  let body: React.JSX.Element;
  let accounts: Account[] = [];
  if (resource.state === 'loading') body = <Loading />;
  else if (resource.state === 'error') body = <ErrorState error={resource.error} onRetry={reload} />;
  else {
    accounts = kind === 'runtime' ? resource.data.accounts : [];
    const hostConnected = secrets.state === 'ready' && secrets.data.some((s) => s.name.startsWith('forge.') && s.set);
    const empty = kind === 'runtime' ? accounts.length === 0 : !hostConnected;
    body = empty ? (
      <EmptyState
        sentence={kind === 'runtime' ? t('settings.accounts.empty_ai') : t('settings.accounts.empty_host')}
        action={{
          label: kind === 'runtime' ? t('settings.accounts.add_ai') : t('settings.accounts.add_host'),
          onClick: () => {
            setAdding(true);
          },
        }}
      />
    ) : (
      <>
        {kind === 'runtime' && (
          <RuledList label={t('settings.accounts.title')}>
            {accounts.map((a) => (
              <AccountEntry key={a.id} account={a} />
            ))}
          </RuledList>
        )}
        <div className="set-actions">
          <Button
            variant="second"
            onClick={() => {
              setAdding(true);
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
      {body}
      {added && (
        <p className="set-result" role="status">
          {t('settings.add.done')}
        </p>
      )}
      <SectionFields section={section} />
      {kind === 'runtime' && <Models accounts={accounts} />}
      {adding && (
        <AddAccount
          kind={kind}
          onClose={() => {
            setAdding(false);
          }}
          onDone={() => {
            setAdding(false);
            setAdded(true);
            reload();
          }}
        />
      )}
    </>
  );
}
