// Add an AI provider or a code host: the same steps as setup (spec 10 sections 3.4, 3.5). The AI provider is the
// component setup uses (web/src/ai); a code host takes its fields after its terms.
import { useRef, useState } from 'react';
import type { AuthOption, SetupState, SetupStepBody } from '../../api/types.ts';
import { useApi } from '../../api/context.tsx';
import { useAction, useResource } from '../../api/hooks.ts';
import { ApiRequestError } from '../../api/errors.ts';
import { AiConnect } from '../../ai/AiConnect.tsx';
import type { AiActions, AiOption, KeyFailure } from '../../ai/model.ts';
import { safeWebAddress } from '../setup/folderCheck.ts';
import { Button, Choice, Dialog, ErrorState, Field, Loading, Tick } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';

export type AccountKind = 'runtime' | 'forge';

const KEY_FAILURES: Partial<Record<string, KeyFailure['why']>> = { key_refused: 'wrong_key', no_model_access: 'no_model_access', no_connection: 'no_connection' };

/** The kernel's routes behind the shared AI connection. */
function useKernelActions(options: readonly AuthOption[], refresh: () => void): AiActions {
  const client = useApi();
  const send = async (body: SetupStepBody): Promise<void> => {
    await client.call('POST /setup/{step}', { params: { step: 'runtime' }, body });
  };
  return {
    addKey: async (option, key, accept_terms) => {
      const login = options.find((o) => o.id === option)?.login;
      const name = login?.kind === 'secret' ? (login.fields[0]?.name ?? '') : '';
      try {
        await send({ step: 'runtime', action: 'add_account', option, fields: { [name]: key }, accept_terms });
        return null;
      } catch (e) {
        const why = e instanceof ApiRequestError ? KEY_FAILURES[e.serverCode] : undefined;
        if (why === undefined) throw e;
        return { why, message: '' };
      }
    },
    install: (option, accept_terms) => send({ step: 'runtime', action: 'install_program', option, accept_terms }),
    signIn: (option, accept_terms, account) => send({ step: 'runtime', action: 'sign_in', option, accept_terms, ...(account === undefined ? {} : { account }) }),
    sendCode: (account, code) => send({ step: 'runtime', action: 'sign_in_code', account, code }),
    cancelSignIn: (account) => send({ step: 'runtime', action: 'cancel_sign_in', account }),
    refresh,
  };
}

interface Props {
  kind: AccountKind;
  setup: SetupState;
  /** The setup state is being read again. */
  reading: boolean;
  refresh: () => void;
  again?: { option: string; account: string } | undefined;
  onClose: () => void;
  onDone: () => void;
}

export function AddAccount(props: Props): React.JSX.Element {
  const { kind, onClose } = props;
  const { t } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /catalogue', { signal }), []);
  const title = kind === 'runtime' ? t('settings.add.title_ai') : t('settings.add.title_host');
  const close = (
    <Button variant="second" onClick={onClose}>
      {t('ui.dialog.close')}
    </Button>
  );
  if (resource.state !== 'ready') {
    return (
      <Dialog title={title} onClose={onClose} actions={close}>
        {resource.state === 'loading' ? <Loading /> : <ErrorState error={resource.error} onRetry={reload} />}
      </Dialog>
    );
  }
  if (kind === 'forge') return <AddHost {...props} title={title} options={resource.data.forge} />;
  return (
    <Dialog title={title} onClose={onClose} actions={close}>
      <AddProvider {...props} options={resource.data.runtime} />
    </Dialog>
  );
}

/** What has to be agreed to: the option's own terms, or those of the program it needs. */
function termsOf(o: AuthOption): { note: string; link: string | null } | null {
  const note = o.terms_note ?? '';
  const link = o.terms_link ?? o.program?.terms_link ?? null;
  return note === '' && link === null ? null : { note, link };
}

function AddProvider({ options, setup, reading, refresh, again, onDone }: Props & { options: AuthOption[] }): React.JSX.Element {
  const { t, tk } = useWords();
  const actions = useKernelActions(options, refresh);
  // Practice mode takes nothing: it is always there and is not something to add.
  const offered = options
    .filter((o) => o.login.kind !== 'secret' || o.login.fields.length > 0)
    .map((o): AiOption => ({
      id: o.id,
      name: o.provider,
      effect: tk(o.mode === 'subscription' ? 'ai.mode.subscription' : o.mode === 'api_key' ? 'ai.mode.api_key' : `settings.accounts.mode.${o.mode}`),
      how: '',
      recommended: o.recommended,
      unavailable: o.not_yet,
      terms: termsOf(o),
      signIn: o.login.kind !== 'secret',
      keyLabel: o.login.kind === 'secret' ? (o.login.fields[0]?.label ?? '') : '',
      program: o.program?.name ?? null,
    }));
  if (offered.length === 0) return <p>{t('settings.add.none')}</p>;
  return <AiConnect options={offered} state={{ programs: setup.programs, signIns: setup.sign_ins, reading }} actions={actions} again={again} onConnected={onDone} />;
}

function AddHost({ title, options, onClose, onDone }: Props & { title: string; options: AuthOption[] }): React.JSX.Element {
  const { t, tk } = useWords();
  const [option, setOption] = useState<AuthOption | null>(null);
  const [agreed, setAgreed] = useState(false);
  // The secrets stay in their fields until they are sent: never in the page's state, and so in no attribute.
  const boxes = useRef<HTMLDivElement>(null);
  const terms = option === null ? null : termsOf(option);
  const add = useAction((c, o: AuthOption, f: Record<string, string>) =>
    c.call('POST /setup/{step}', { params: { step: 'forge' }, body: { step: 'forge', action: 'add_connection', option: o.id, fields: f, accept_terms: termsOf(o) !== null } }),
  );
  const ready = option !== null && (terms === null || agreed);
  const connect = (): void => {
    if (option === null || !ready || add.action.state === 'running') return;
    const fields: Record<string, string> = {};
    for (const input of boxes.current?.querySelectorAll('input') ?? []) {
      fields[input.name] = input.value;
      input.value = '';
    }
    void add.run(option, fields).then((done) => {
      if (done !== null) onDone();
    });
  };
  // Nothing sent was kept, so trying again is typing it again; with nothing to type it is asked again.
  const tryAgain = (): void => {
    add.reset();
    const first = boxes.current?.querySelector('input') ?? null;
    if (first !== null) {
      first.focus();
      return;
    }
    close();
    connect();
  };
  // Puts the sentence away; the keyboard stays in the dialog, not the page.
  const close = (): void => {
    add.reset();
    boxes.current?.closest('[role="dialog"]')?.querySelector<HTMLElement>('.ui-dialog__actions button')?.focus();
  };

  if (option === null) {
    return (
      <Dialog
        title={title}
        onClose={onClose}
        actions={
          <Button variant="second" onClick={onClose}>
            {t('ui.dialog.cancel')}
          </Button>
        }
      >
        {options.length === 0 ? (
          <p>{t('settings.add.none')}</p>
        ) : (
          <Choice
            label={t('settings.add.pick')}
            stacked
            options={options.map((o) => ({ id: o.id, label: o.provider, effect: tk(`settings.accounts.mode.${o.mode}`) }))}
            onPick={(id) => {
              setOption(options.find((o) => o.id === id) ?? null);
              setAgreed(false);
              add.reset();
            }}
          />
        )}
      </Dialog>
    );
  }

  const link = terms?.link == null ? null : safeWebAddress(terms.link);
  const secretFields = option.login.kind === 'secret' ? option.login.fields : [];
  return (
    <Dialog
      title={option.provider}
      onClose={onClose}
      actions={
        <>
          <Button variant="main" off={!ready || add.action.state === 'running'} onClick={connect}>
            {add.action.state === 'running' ? t('settings.add.connecting') : t('settings.add.connect')}
          </Button>
          <Button
            variant="second"
            onClick={() => {
              setOption(null);
              add.reset();
            }}
          >
            {t('settings.add.back')}
          </Button>
        </>
      }
    >
      {terms !== null && (
        <>
          {terms.note !== '' && <p>{terms.note}</p>}
          {link !== null && (
            <p>
              <a href={link} target="_blank" rel="noopener noreferrer">
                {t('ai.terms.link')}
              </a>
            </p>
          )}
          <Tick label={t(link === null ? 'ai.terms.agree_note' : 'ai.terms.agree')} checked={agreed} onChange={setAgreed} />
        </>
      )}
      <p>{secretFields.length > 0 ? t('settings.add.fields_intro') : t('settings.add.own_login')}</p>
      <p className="set-note">{t('settings.add.will_check', { description: option.probe.description })}</p>
      <div ref={boxes} key={option.id}>
        {ready &&
          secretFields.map((f) => (
            <Field
              key={f.name}
              name={f.name}
              type="password"
              autoComplete="off"
              spellCheck={false}
              label={f.label}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  connect();
                }
              }}
            />
          ))}
      </div>
      {add.action.state === 'failed' && <ErrorState error={add.action.error} onRetry={tryAgain} handlers={{ dismiss: add.action.error.code === 'not_available_yet' ? close : tryAgain }} />}
    </Dialog>
  );
}
