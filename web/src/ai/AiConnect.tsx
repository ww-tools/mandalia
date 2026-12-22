// Connecting an AI provider, the same in setup and in Settings (spec 10 section 3.4): choose, agree to the vendor's
// terms, then either a key, or the vendor's program and its own sign-in. A key or a code is read from its field,
// the field is emptied at once, and the page keeps neither.
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type { ProgramState, SignInState } from '../api/types.ts';
import { ApiRequestError } from '../api/errors.ts';
import { safeWebAddress } from '../views/setup/folderCheck.ts';
import { Button, Choice, ErrorState, Field, Tick } from '../ui/index.ts';
import { useWords } from '../words/index.ts';
import type { WordKey } from '../words/index.ts';
import { underWay } from './model.ts';
import type { AiActions, AiOption, AiState, KeyFailure } from './model.ts';
import './ai.css';

const KEY_WORDS = { wrong_key: 'ai.key.wrong', no_model_access: 'ai.key.no_model', no_connection: 'ai.key.offline' } as const satisfies Record<string, WordKey>;

interface Props {
  options: readonly AiOption[];
  /** Null where signing in cannot be done from this page. */
  state: AiState | null;
  actions: AiActions;
  /** The account to sign in again, and its option. */
  again?: { option: string; account: string } | undefined;
  /** More to ask before the key or the sign-in, once the terms are agreed. */
  children?: ReactNode;
  /** A key was stored. */
  onConnected: () => void;
  pollMs?: number;
}

/** One action at a time; what it threw is kept to be shown, until the next one or until it is put away. */
function useRun(refresh: () => void): { busy: boolean; failed: unknown; run: (task: () => Promise<void>) => void; clear: () => void } {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<unknown>(null);
  const running = useRef(false);
  const run = (task: () => Promise<void>): void => {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    setFailed(null);
    void task()
      .catch((e: unknown) => {
        setFailed(e);
      })
      .finally(() => {
        running.current = false;
        setBusy(false);
        refresh();
      });
  };
  const clear = (): void => {
    setFailed(null);
  };
  return { busy, failed, run, clear };
}

/** What went wrong, with the button that tries it once more (U4). */
function Failure({ error, onRetry, onClose }: { error: unknown; onRetry: () => void; onClose: () => void }): React.JSX.Element {
  const { t } = useWords();
  const box = useRef<HTMLDivElement>(null);
  // The button goes away with the sentence: the keyboard stays with the connection, not the page.
  const keep = (then: () => void) => (): void => {
    box.current?.closest<HTMLElement>('.ai-connect')?.focus({ preventScroll: true });
    then();
  };
  const again = keep(onRetry);
  // A button that says "Close" only closes; the others that put a sentence away go back to what was asked.
  const dismiss = error instanceof ApiRequestError && error.code === 'not_available_yet' ? keep(onClose) : again;
  return (
    <div ref={box}>
      {error instanceof ApiRequestError ? (
        <ErrorState error={error} onRetry={again} handlers={{ dismiss }} />
      ) : (
        <>
          <p className="ui-field__error" role="alert">
            {error instanceof Error && error.message !== '' ? error.message : t('ai.failed')}
          </p>
          <Button variant="second" onClick={again}>
            {t('ui.try_again')}
          </Button>
        </>
      )}
    </div>
  );
}

/** Puts the person back in the secret field: the page kept nothing of it, so trying again is typing it again. */
function typeAgain(form: React.RefObject<HTMLFormElement | null>): void {
  const input = form.current?.elements.namedItem('secret');
  if (input instanceof HTMLInputElement) input.focus();
}

/** A form with one secret field. The field is not held in the page's state, and is emptied as it is read. */
function SecretForm({ form, label, help, button, empty, error, busy, onSend }: { form: React.RefObject<HTMLFormElement | null>; label: string; help: string; button: string; empty: string; error: string | undefined; busy: boolean; onSend: (value: string) => void }): React.JSX.Element {
  const [missing, setMissing] = useState(false);
  return (
    <form
      ref={form}
      className="ai-form"
      noValidate
      onSubmit={(e) => {
        e.preventDefault();
        const input = e.currentTarget.elements.namedItem('secret');
        if (!(input instanceof HTMLInputElement) || busy) return;
        const value = input.value.trim();
        input.value = '';
        setMissing(value === '');
        if (value !== '') onSend(value);
      }}
    >
      <Field name="secret" type="password" autoComplete="off" autoCorrect="off" spellCheck={false} label={label} help={help === '' ? undefined : help} error={missing ? empty : error} />
      <Button type="submit" off={busy}>
        {button}
      </Button>
    </form>
  );
}

function KeyPart({ option, actions, onConnected }: { option: AiOption; actions: AiActions; onConnected: () => void }): React.JSX.Element {
  const { t } = useWords();
  const [failure, setFailure] = useState<KeyFailure | null>(null);
  const { busy, failed, run, clear } = useRun(actions.refresh);
  const form = useRef<HTMLFormElement>(null);
  const error = failure === null ? undefined : failure.why === 'other' ? failure.message : t(KEY_WORDS[failure.why]);
  return (
    <>
      {option.how !== '' && <p>{option.how}</p>}
      <SecretForm
        form={form}
        label={option.keyLabel}
        help={t('ai.key.help')}
        button={busy ? t('ai.key.sending') : t('ai.key.send')}
        empty={t('ai.key.empty')}
        error={error}
        busy={busy}
        onSend={(key) => {
          setFailure(null);
          run(async () => {
            const refused = await actions.addKey(option.id, key, option.terms !== null);
            if (refused === null) onConnected();
            else setFailure(refused);
          });
        }}
      />
      {failed !== null && (
        <Failure
          error={failed}
          onRetry={() => {
            clear();
            typeAgain(form);
          }}
          onClose={clear}
        />
      )}
    </>
  );
}

function useSize(): (bytes: number) => string {
  const { t } = useWords();
  return (bytes) => t('ai.program.size', { n: Math.round(bytes / 1_000_000) });
}

function ProgramPart({ program, option, ready, actions }: { program: ProgramState; option: AiOption; ready: boolean; actions: AiActions }): React.JSX.Element | null {
  const { t } = useWords();
  const size = useSize();
  const { busy, failed, run, clear } = useRun(actions.refresh);
  const install = (): void => {
    run(() => actions.install(option.id, option.terms !== null));
  };
  const { name } = program;
  switch (program.state) {
    case 'installed':
      return null;
    case 'unnamed':
      return <p role="status">{t('ai.program.unnamed', { name })}</p>;
    case 'installing':
      return (
        <div className="ai-progress">
          <p role="status">{t('ai.program.installing', { name })}</p>
          <progress max={program.size_bytes} value={program.done_bytes} aria-label={t('ai.program.installing', { name })} />
          <p className="ui-field__help">{t('ai.program.progress', { done: size(program.done_bytes), size: size(program.size_bytes) })}</p>
        </div>
      );
    case 'not_installed':
    case 'failed':
      return (
        <>
          {program.state === 'failed' ? (
            <p className="ui-field__error" role="alert">
              {t('ai.program.failed', { name, reason: program.reason })}
            </p>
          ) : (
            <p>{t('ai.program.needed', { name, size: size(program.size_bytes) })}</p>
          )}
          {ready && (
            <Button off={busy} onClick={install}>
              {program.state === 'failed' ? t('ai.program.again') : t('ai.program.install')}
            </Button>
          )}
          {ready && failed !== null && <Failure error={failed} onRetry={install} onClose={clear} />}
        </>
      );
  }
}

function SignInPart({ option, signIn, account, ready, actions }: { option: AiOption; signIn: SignInState | undefined; account: string | undefined; ready: boolean; actions: AiActions }): React.JSX.Element {
  const { t } = useWords();
  const { busy, failed, run, clear } = useRun(actions.refresh);
  // Cancelling never waits for the request that is on its way.
  const stop = useRun(actions.refresh);
  const form = useRef<HTMLFormElement>(null);
  // What "Try again" does, set by the action that may fail: the same request, except for a code, which is not kept.
  const retry = useRef<() => void>(() => undefined);
  const retryStop = useRef<() => void>(() => undefined);
  // The agreement as it is now, not as it was at the first try.
  const agreed = useRef(ready);
  agreed.current = ready;
  // Starting sends the agreement, so it is offered only once the terms are agreed.
  const start = (which: string | undefined, label: string): React.JSX.Element | null =>
    ready ? (
      <Button
        off={busy}
        onClick={() => {
          const send = (): void => {
            run(() => actions.signIn(option.id, option.terms !== null, which));
          };
          // Trying again after the box was unticked only puts the error away.
          retry.current = () => {
            if (agreed.current) send();
            else clear();
          };
          send();
        }}
      >
        {label}
      </Button>
    ) : null;
  const cancel = (id: string): React.JSX.Element => (
    <Button
      variant="second"
      onClick={() => {
        retryStop.current = () => {
          stop.run(() => actions.cancelSignIn(id));
        };
        retryStop.current();
      }}
    >
      {t('ai.signin.cancel')}
    </Button>
  );
  let body: React.JSX.Element;
  switch (signIn?.state) {
    case 'starting':
    case 'checking':
      body = (
        <>
          <p role="status">{signIn.state === 'starting' ? t('ai.signin.starting') : t('ai.signin.checking')}</p>
          {cancel(signIn.account)}
        </>
      );
      break;
    case 'waiting': {
      const link = safeWebAddress(signIn.link);
      const id = signIn.account;
      body = (
        <>
          {link !== null && (
            <p>
              <a className="ui-btn ui-btn--main" href={link} target="_blank" rel="noopener noreferrer">
                {t('ai.signin.open')}
              </a>
            </p>
          )}
          <p role="status">{t('ai.signin.steps')}</p>
          <SecretForm
            form={form}
            label={t('ai.signin.code')}
            help=""
            button={t('ai.signin.send')}
            empty={t('ai.signin.code_empty')}
            error={undefined}
            busy={busy}
            onSend={(code) => {
              retry.current = () => {
                clear();
                typeAgain(form);
              };
              run(() => actions.sendCode(id, code));
            }}
          />
          {cancel(id)}
        </>
      );
      break;
    }
    case 'done':
      body = (
        <>
          <p role="status">{t('ai.signin.done')}</p>
          {start(undefined, t('ai.signin.another'))}
        </>
      );
      break;
    case 'cancelled':
    case 'timed_out':
    case 'failed':
    case undefined:
      body = (
        <>
          {signIn?.state === 'failed' ? (
            <p className="ui-field__error" role="alert">
              {t('ai.signin.failed', { reason: signIn.reason })}
            </p>
          ) : signIn === undefined ? (
            <p>{t('ai.signin.intro')}</p>
          ) : (
            <p role="status">{signIn.state === 'cancelled' ? t('ai.signin.cancelled') : t('ai.signin.timed_out')}</p>
          )}
          {start(account, t('ai.signin.start'))}
        </>
      );
      break;
  }
  return (
    <div className="ai-signin">
      {body}
      {failed !== null && (
        <Failure
          error={failed}
          onRetry={() => {
            retry.current();
          }}
          onClose={clear}
        />
      )}
      {stop.failed !== null && (
        <Failure
          error={stop.failed}
          onRetry={() => {
            retryStop.current();
          }}
          onClose={stop.clear}
        />
      )}
    </div>
  );
}

const going = (s: SignInState): boolean => s.state === 'starting' || s.state === 'waiting' || s.state === 'checking';

/** What a page that comes back to something going on starts with: the option that signs in, else the program's. */
function goingOn(options: readonly AiOption[], state: AiState | null): string | null {
  const signIn = state?.signIns.find(going);
  if (signIn !== undefined) return signIn.option;
  const installing = state?.programs.find((p) => p.state === 'installing')?.name;
  const users = options.filter((o) => installing !== undefined && o.program === installing);
  return (users.find((o) => o.signIn) ?? users[0])?.id ?? null;
}

/**
 * The sign-in to show: the one going on, else the last. An account being signed in again may still carry the "done" of
 * an earlier sign-in, which says nothing about now.
 */
function useSignIn(state: AiState | null, option: string | undefined, account: string | undefined): SignInState | undefined {
  const [old, setOld] = useState(() => account !== undefined && state?.signIns.some((s) => s.account === account && s.state === 'done') === true);
  const mine = state?.signIns.filter((s) => s.option === option && (account === undefined || s.account === account)) ?? [];
  const signIn = mine.find(going) ?? mine.at(-1);
  if (old && signIn !== undefined && signIn.state !== 'done') setOld(false);
  return old && signIn?.state === 'done' ? undefined : signIn;
}

/** A step that replaces what had the focus would drop it to the page, out of a dialog's keys: it is taken back. */
function useKeptFocus(step: string): React.RefObject<HTMLDivElement | null> {
  const box = useRef<HTMLDivElement>(null);
  const last = useRef(step);
  useEffect(() => {
    if (last.current === step) return;
    last.current = step;
    if (document.activeElement === null || document.activeElement === document.body) box.current?.focus({ preventScroll: true });
  }, [step]);
  return box;
}

export function AiConnect({ options, state, actions, again, children, onConnected, pollMs = 1000 }: Props): React.JSX.Element {
  const { t } = useWords();
  // A sign-in that is still going on is shown again when the page comes back to it.
  const [chosenId, setChosenId] = useState<string | null>(() => again?.option ?? goingOn(options, state));
  const [agreed, setAgreed] = useState(false);
  const chosen = options.find((o) => o.id === chosenId && o.unavailable === null) ?? null;

  const looking = state !== null && underWay(state);
  const refresh = useRef(actions.refresh);
  refresh.current = actions.refresh;
  // A look that is still being read is not cut short by the next one, however slow the answer.
  const reading = useRef(false);
  reading.current = state?.reading === true;
  useEffect(() => {
    if (!looking) return;
    const timer = setInterval(() => {
      if (!reading.current) refresh.current();
    }, pollMs);
    return () => {
      clearInterval(timer);
    };
  }, [looking, pollMs]);

  const ready = chosen !== null && (chosen.terms === null || agreed);
  const link = chosen?.terms?.link === undefined || chosen.terms.link === null ? null : safeWebAddress(chosen.terms.link);
  const program = state?.programs.find((p) => p.name === chosen?.program);
  const signIn = useSignIn(state, chosen?.id, again?.account);
  // A sign-in this page has seen going on is followed to its end, also after a reload left the box unticked.
  const followed = useRef(new Set<string>());
  if (signIn !== undefined && going(signIn)) followed.current.add(signIn.account);
  const following = signIn !== undefined && followed.current.has(signIn.account);
  const signing = chosen?.signIn === true && (ready || following);
  const box = useKeptFocus([chosen?.id, program?.state, signIn?.state, signIn?.account].join(' '));

  return (
    <div ref={box} className="ai-connect" tabIndex={-1}>
      <Choice
        label={t('ai.pick')}
        stacked
        chosen={chosen?.id ?? null}
        options={options.map((o) => ({ id: o.id, label: o.name, effect: o.unavailable === null ? o.effect : t('ai.not_yet', { reason: o.unavailable }), recommended: o.recommended, disabled: o.unavailable !== null }))}
        onPick={(id) => {
          setChosenId(id);
          setAgreed(false);
        }}
      />
      {chosen !== null && (
        <div key={chosen.id} className="ai-connect__form">
          {chosen.terms !== null && (
            <>
              {chosen.terms.note !== '' && <p>{chosen.terms.note}</p>}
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
          {!ready && !following && <p className="ui-field__help">{t('ai.terms.first')}</p>}
          {ready && children}
          {/* A key is tried without the program, so the program never holds the key back. */}
          {program !== undefined && (ready || signing || program.state === 'installing') && <ProgramPart program={program} option={chosen} ready={ready} actions={actions} />}
          {ready && !chosen.signIn && (
            <KeyPart
              option={chosen}
              actions={actions}
              onConnected={() => {
                setChosenId(null);
                onConnected();
              }}
            />
          )}
          {ready && chosen.signIn && state === null && <p>{t('ai.signin.later')}</p>}
          {signing && state !== null && (program === undefined || program.state === 'installed') && <SignInPart option={chosen} signIn={signIn} account={again?.account} ready={ready} actions={actions} />}
        </div>
      )}
    </div>
  );
}
