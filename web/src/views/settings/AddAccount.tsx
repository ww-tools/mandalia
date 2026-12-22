// Add an AI provider or a code host: the same steps as setup (spec 10 sections 3.4, 3.5): choose, read the terms
// paragraph, paste the secret fields (write-only), and mandalia checks it.
import { useState } from 'react';
import type { AuthOption } from '../../api/types.ts';
import { useAction, useResource } from '../../api/hooks.ts';
import { Button, Choice, Dialog, ErrorState, Field, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';

export type AccountKind = 'runtime' | 'forge';

export function AddAccount({ kind, onClose, onDone }: { kind: AccountKind; onClose: () => void; onDone: () => void }): React.JSX.Element {
  const { t, tk } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /catalogue', { signal }), []);
  const [option, setOption] = useState<AuthOption | null>(null);
  const [accepted, setAccepted] = useState(false);
  const [fields, setFields] = useState<Record<string, string>>({});
  const add = useAction((c, o: AuthOption, f: Record<string, string>) =>
    c.call('POST /setup/{step}', {
      params: { step: kind },
      body: kind === 'runtime' ? { step: 'runtime', action: 'add_account', option: o.id, fields: f } : { step: 'forge', action: 'add_connection', option: o.id, fields: f },
    }),
  );
  const title = kind === 'runtime' ? t('settings.add.title_ai') : t('settings.add.title_host');
  const connect = (): void => {
    if (option === null || add.action.state === 'running') return;
    void add.run(option, fields).then((done) => {
      if (done !== null) {
        setFields({});
        onDone();
      }
    });
  };

  if (resource.state === 'loading') {
    return (
      <Dialog title={title} onClose={onClose}>
        <Loading />
      </Dialog>
    );
  }
  if (resource.state === 'error') {
    return (
      <Dialog title={title} onClose={onClose} actions={<Button variant="second" onClick={onClose}>{t('ui.dialog.close')}</Button>}>
        <ErrorState error={resource.error} onRetry={reload} />
      </Dialog>
    );
  }
  const options = kind === 'runtime' ? resource.data.runtime : resource.data.forge;
  const close = (
    <Button variant="second" onClick={onClose}>
      {t('ui.dialog.cancel')}
    </Button>
  );

  if (option === null) {
    return (
      <Dialog title={title} onClose={onClose} actions={close}>
        {options.length === 0 ? (
          <p>{t('settings.add.none')}</p>
        ) : (
          <Choice
            label={t('settings.add.pick')}
            stacked
            options={options.map((o) => ({ id: o.id, label: o.provider, effect: tk(`settings.accounts.mode.${o.mode}`) }))}
            onPick={(id) => {
              setOption(options.find((o) => o.id === id) ?? null);
              setAccepted(false);
              setFields({});
              add.reset();
            }}
          />
        )}
      </Dialog>
    );
  }

  const back = (
    <Button
      variant="second"
      onClick={() => {
        setOption(null);
        setFields({});
        add.reset();
      }}
    >
      {t('settings.add.back')}
    </Button>
  );

  if (option.terms_note !== null && !accepted) {
    return (
      <Dialog
        title={t('settings.add.terms_title')}
        onClose={onClose}
        actions={
          <>
            <Button
              variant="main"
              onClick={() => {
                setAccepted(true);
              }}
            >
              {t('settings.add.terms_accept')}
            </Button>
            {back}
          </>
        }
      >
        <p>{option.terms_note}</p>
      </Dialog>
    );
  }

  const secretFields = option.login.kind === 'secret' ? option.login.fields : [];
  return (
    <Dialog
      title={option.provider}
      onClose={onClose}
      actions={
        <>
          <Button variant="main" aria-disabled={add.action.state === 'running'} onClick={connect}>
            {add.action.state === 'running' ? t('settings.add.connecting') : t('settings.add.connect')}
          </Button>
          {back}
        </>
      }
    >
      <p>{secretFields.length > 0 ? t('settings.add.fields_intro') : t('settings.add.own_login')}</p>
      <p className="set-note">{t('settings.add.will_check', { description: option.probe.description })}</p>
      {secretFields.map((f) => (
        <Field
          key={f.name}
          type="password"
          autoComplete="off"
          spellCheck={false}
          label={f.label}
          value={fields[f.name] ?? ''}
          onChange={(e) => {
            setFields({ ...fields, [f.name]: e.target.value });
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              connect();
            }
          }}
        />
      ))}
      {add.action.state === 'failed' && <ErrorState error={add.action.error} onRetry={connect} />}
    </Dialog>
  );
}

export type { WordKey };
