// The AI provider and the code host (spec 10 sections 3.4 and 3.5). A secret is typed into a masked field, sent once
// to the setup program on this computer, tested with its provider, and forgotten by the page. The AI provider is
// added with the component Settings uses (web/src/ai).
import { useState } from 'react';
import { AiAccount } from '../../../ai/AiAccount.tsx';
import { AiConnect } from '../../../ai/AiConnect.tsx';
import type { AiActions, AiOption } from '../../../ai/model.ts';
import { Button, ConfirmDialog, Field, MaskedField, Tick } from '../../../ui/index.ts';
import { t as say, tn, useWords } from '../../../words/index.ts';
import { isWizardError } from '../client.ts';
import type { Controller } from '../controller.ts';
import { PageLayout } from '../PageLayout.tsx';
import { problemFromError } from '../problems.ts';
import type { AuthOption, OptionKind, ProbeOutcome, SecretMeta } from '../types.ts';

function probeSentence(probe: ProbeOutcome): string {
  switch (probe.result) {
    case 'proven': {
      const parts = [probe.identity === '' ? say('setup.probe.accepted') : say('setup.probe.accepted_as', { identity: probe.identity })];
      if (probe.reach.length > 0) parts.push(tn('setup.probe.reach', probe.reach.length));
      if (probe.note !== '') parts.push(probe.note);
      return parts.join(' ');
    }
    case 'unproven':
    case 'rejected':
    case 'unreachable':
      return probe.reason;
  }
}

function aiOption(o: AuthOption): AiOption {
  return {
    id: o.id,
    name: o.label,
    effect: o.summary,
    how: o.mode === 'subscription' ? '' : o.how_to,
    recommended: o.recommended === true,
    unavailable: o.unavailable ?? null,
    terms: o.terms_note === '' ? null : { note: o.terms_note, link: o.terms_link ?? null },
    signIn: o.mode === 'subscription',
    keyLabel: o.field_label,
    program: o.program ?? null,
  };
}

/** The setup program's addresses behind the shared AI connection. */
function AddProvider({ ctl, onSaved }: { ctl: Controller; onSaved: (message: string) => void }): React.JSX.Element {
  const { t } = useWords();
  const view = ctl.view;
  const [typed, setTyped] = useState('');
  // A new account does not take the name, and so the place, of one that is already there.
  const used = new Set(view.state.answers.runtime_account.map((a) => a.id));
  let free = 'main';
  for (let n = 2; used.has(free); n += 1) free = `main-${n}`;
  const account = typed === '' ? free : typed;
  const options = view.options.filter((o) => o.kind === 'runtime').map(aiOption);

  /** A lost window is the whole page's matter; anything else is said where it was asked. */
  const guard = async <T,>(task: () => Promise<T>): Promise<T> => {
    try {
      return await task();
    } catch (e) {
      if (!isWizardError(e)) throw e;
      if (e.failure === 'unreachable' || e.failure === 'signed_out') ctl.reload();
      throw new Error(problemFromError(e).means, { cause: e });
    }
  };
  const actions: AiActions = {
    addKey: (option, value, accept_terms) =>
      guard(async () => {
        const reply = await ctl.client.saveCredential({ kind: 'runtime', account: account.trim(), option, accept_terms, value });
        const { outcome } = reply;
        if (reply.stored) {
          onSaved(reply.message);
          return null;
        }
        const why = outcome.result === 'unreachable' ? (outcome.why ?? 'no_connection') : outcome.result === 'rejected' ? outcome.why : undefined;
        return { why: why ?? 'other', message: reply.message };
      }),
    install: (option, accept) => guard(() => ctl.client.installProgram(option, accept)),
    signIn: (option, accept, again) => guard(() => ctl.client.signIn(option, again ?? account.trim(), accept)),
    sendCode: (which, code) => guard(() => ctl.client.signInCode(which, code)),
    cancelSignIn: (which) => guard(() => ctl.client.cancelSignIn(which)),
    refresh: ctl.reload,
  };

  if (options.length === 0) return <p>{t('setup.connect.no_options')}</p>;
  return (
    <AiConnect options={options} state={view.ai === undefined ? null : { programs: view.ai.programs, signIns: view.ai.sign_ins }} actions={actions} onConnected={ctl.reload}>
      <Field label={t('setup.connect.account.label')} help={t('setup.connect.account.help')} value={account} autoComplete="off" spellCheck={false} onChange={(e) => { setTyped(e.target.value); }} />
    </AiConnect>
  );
}

export function ConnectPage({ ctl, kind }: { ctl: Controller; kind: OptionKind }): React.JSX.Element {
  const { t } = useWords();
  const view = ctl.view;
  const runtime = kind === 'runtime';
  const options: AuthOption[] = view.options.filter((o) => o.kind === kind);
  const accounts = runtime ? view.state.answers.runtime_account : view.state.answers.forge;
  const [chosenId, setChosenId] = useState<string | null>(null);
  const [accept, setAccept] = useState(false);
  const [account, setAccount] = useState('');
  const [error, setError] = useState<string | undefined>(undefined);
  const [saved, setSaved] = useState('');
  const [round, setRound] = useState(0);
  const [removing, setRemoving] = useState<string | null>(null);
  const chosen = options.find((o) => o.id === chosenId) ?? null;
  const accountName = account !== '' ? account : chosen === null ? '' : runtime ? 'main' : chosen.adapter;
  const termsOk = chosen === null || chosen.terms_note === '' || accept;

  const pick = (id: string): void => {
    setChosenId(id);
    setAccept(false);
    setAccount('');
    setError(undefined);
    setSaved('');
  };

  const onSave = async (value: string): Promise<void> => {
    if (chosen === null) return;
    setError(undefined);
    try {
      const reply = await ctl.client.saveCredential({ kind, account: accountName.trim(), option: chosen.id, accept_terms: accept, value });
      if (!reply.stored) {
        setError(reply.message);
        throw new Error('not stored');
      }
      setSaved(reply.message);
      setChosenId(null);
      setRound((n) => n + 1);
      ctl.reload();
    } catch (e) {
      if (isWizardError(e)) {
        if (e.failure === 'unreachable' || e.failure === 'signed_out') ctl.reload();
        else setError(problemFromError(e).means);
      }
      throw e;
    }
  };

  const remove = (id: string): void => {
    setRemoving(null);
    ctl.work('setup.busy.removing', async () => {
      await ctl.client.removeCredential(kind, id);
      return undefined;
    });
  };

  const commit = (): void => {
    ctl.work('setup.busy.checking', async () => ((await ctl.runSteps([kind])) ? ctl.page.id === 'runtime' ? 'forge' : 'options' : undefined));
  };

  const metaOf = (id: string): SecretMeta | undefined => view.credentials.find((c) => c.kind === kind && c.account === id);
  const removingMeta = removing === null ? undefined : metaOf(removing);

  return (
    <PageLayout
      ctl={ctl}
      title={runtime ? t('setup.page.runtime.title') : t('setup.page.forge.title')}
      lead={runtime ? t('setup.runtime.lead') : t('setup.forge.lead')}
      footer={{ main: { label: t('setup.save_continue'), onClick: commit } }}
    >
      <ol className="setup-accounts" aria-label={runtime ? t('setup.page.runtime.title') : t('setup.page.forge.title')}>
        <li className="setup-accounts__item">
          <p className="setup-accounts__name">{runtime ? t('setup.runtime.practice') : t('setup.forge.local')}</p>
          <p className="ui-field__help">{runtime ? t('setup.runtime.practice.help') : t('setup.forge.local.help')}</p>
        </li>
        {accounts.map((a) => {
          const option = view.options.find((o) => o.id === a.option);
          const meta = metaOf(a.id);
          const state = runtime ? view.ai?.accounts.find((x) => x.id === a.id) : undefined;
          return (
            <li key={a.id} className="setup-accounts__item">
              <div className="setup-accounts__row">
                <p className="setup-accounts__name">{t('setup.accounts.name', { label: option?.label ?? a.option, id: a.id })}</p>
                <Button
                  variant="text"
                  aria-label={t('setup.accounts.remove', { id: a.id })}
                  onClick={() => {
                    setRemoving(a.id);
                  }}
                >
                  {t('setup.remove')}
                </Button>
              </div>
              <p className="ui-field__help">
                {meta !== undefined
                  ? `${probeSentence(meta.last_probe)} ${t('setup.accounts.fingerprint', { fingerprint: meta.fingerprint })}`
                  : option?.mode === 'subscription'
                    ? t('setup.accounts.signed_in')
                    : t('setup.accounts.missing')}
              </p>
              {state !== undefined && <AiAccount account={state} />}
            </li>
          );
        })}
      </ol>
      {saved !== '' && (
        <p className="setup-saved" role="status">
          {saved}
        </p>
      )}
      <h2>{runtime ? t('setup.runtime.add') : t('setup.forge.add')}</h2>
      {runtime ? (
        <AddProvider ctl={ctl} onSaved={setSaved} />
      ) : options.length === 0 ? (
        <p>{t('setup.connect.no_options')}</p>
      ) : (
        <div role="group" aria-label={t('setup.forge.add')} className="setup-options setup-options--1">
          {options.map((o) => (
            <button
              key={o.id}
              type="button"
              className="setup-option setup-option--wide"
              aria-pressed={chosenId === o.id}
              onClick={() => {
                pick(o.id);
              }}
            >
              <span className="setup-option__name">{o.label}</span>
              <span className="setup-option__faces">{o.recommended === true ? `${o.summary} ${t('ui.choice.recommended')}.` : o.summary}</span>
            </button>
          ))}
        </div>
      )}
      {chosen !== null && (
        <div className="setup-connect__form">
          {chosen.how_to !== '' && <p>{chosen.how_to}</p>}
          {chosen.terms_note !== '' && (
            <>
              <p>{chosen.terms_note}</p>
              <Tick label={t('setup.connect.terms.accept')} checked={accept} onChange={setAccept} />
            </>
          )}
          <Field label={t('setup.connect.account.label')} help={t('setup.connect.account.help')} value={accountName} autoComplete="off" spellCheck={false} onChange={(e) => { setAccount(e.target.value); }} />
          {termsOk ? (
            <MaskedField key={`${chosen.id}-${round}`} label={chosen.field_label} isSet={false} saveLabel={t('setup.connect.test_save')} error={error} onSave={onSave} />
          ) : (
            <p className="ui-field__help">{t('setup.connect.terms.first')}</p>
          )}
          <p className="ui-field__help">{t('setup.connect.secret.help')}</p>
        </div>
      )}
      {view.notes
        .filter((n) => n.kind === kind)
        .map((n) => (
          <p key={n.text} className="setup-hint">
            {n.text}
          </p>
        ))}
      {removing !== null && (
        <ConfirmDialog
          title={t('setup.remove.title', { id: removing })}
          lose={removingMeta === undefined ? t('setup.remove.lose_plain') : t('setup.remove.lose', { hint: removingMeta.revoke_hint })}
          confirmLabel={t('setup.remove.confirm')}
          cancelLabel={t('setup.remove.keep')}
          onConfirm={() => {
            remove(removing);
          }}
          onCancel={() => {
            setRemoving(null);
          }}
        />
      )}
    </PageLayout>
  );
}
