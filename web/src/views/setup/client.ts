// The client of the setup server (crates/setup/src/wizard.rs): plain fetch against the same address that served
// the page. Nothing here keeps a secret: a credential goes out in one request and is not held.
import type { Answers, CredentialReply, CredentialRequest, Listing, OptionKind, StepId, WizardView } from './types.ts';

export type FailureKind =
  /** The setup program did not answer: its window was closed, or the computer is restarting. */
  | 'unreachable'
  /** The server refuses this window: its session is no longer the current one. */
  | 'signed_out'
  /** Another step is still running. */
  | 'busy'
  /** The answer was not accepted; the message says why. */
  | 'invalid'
  /** The server has no such address (an older setup program). */
  | 'missing'
  | 'server';

export class WizardError extends Error {
  readonly failure: FailureKind;
  readonly status: number;
  constructor(failure: FailureKind, message: string, status: number) {
    super(message);
    this.name = 'WizardError';
    this.failure = failure;
    this.status = status;
  }
}

export function isWizardError(error: unknown): error is WizardError {
  return error instanceof WizardError;
}

export interface WizardApi {
  state: () => Promise<WizardView>;
  saveAnswers: (answers: Answers) => Promise<void>;
  run: (step: StepId) => Promise<void>;
  skip: (step: StepId) => Promise<void>;
  install: (acceptTerms: boolean) => Promise<void>;
  saveCredential: (request: CredentialRequest) => Promise<CredentialReply>;
  removeCredential: (kind: OptionKind, account: string) => Promise<void>;
  /** The four below are proposed addresses; the page offers them only when the view carries `ai`. */
  installProgram: (option: string, acceptTerms: boolean) => Promise<void>;
  signIn: (option: string, account: string, acceptTerms: boolean) => Promise<void>;
  signInCode: (account: string, code: string) => Promise<void>;
  cancelSignIn: (account: string) => Promise<void>;
  folders: (path: string) => Promise<Listing>;
  finish: () => Promise<void>;
  /** Proposed address: asks the shell to restart the computer. */
  restart: () => Promise<void>;
}

function kindOf(status: number): FailureKind {
  if (status === 403) return 'signed_out';
  if (status === 409) return 'busy';
  if (status === 400 || status === 422) return 'invalid';
  if (status === 404) return 'missing';
  return 'server';
}

type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

export function createWizardClient(fetchFn: FetchLike = (input, init) => window.fetch(input, init)): WizardApi {
  async function call(path: string, body?: unknown): Promise<unknown> {
    let response: Response;
    try {
      response = await fetchFn(
        path,
        body === undefined ? { credentials: 'same-origin' } : { method: 'POST', credentials: 'same-origin', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) },
      );
    } catch {
      throw new WizardError('unreachable', '', 0);
    }
    let data: unknown = null;
    try {
      data = await response.json();
    } catch {
      // not JSON: the status says enough
    }
    if (!response.ok) {
      const message = typeof data === 'object' && data !== null && 'error' in data && typeof data.error === 'string' ? data.error : '';
      throw new WizardError(kindOf(response.status), message, response.status);
    }
    return data;
  }
  return {
    state: async () => (await call('/api/state')) as WizardView,
    saveAnswers: async (answers) => {
      await call('/api/answers', answers);
    },
    run: async (step) => {
      await call('/api/run', { step });
    },
    skip: async (step) => {
      await call('/api/skip', { step });
    },
    install: async (acceptTerms) => {
      await call('/api/install', { accept_terms: acceptTerms });
    },
    saveCredential: async (request) => (await call('/api/credential', request)) as CredentialReply,
    removeCredential: async (kind, account) => {
      await call('/api/credential/remove', { kind, account });
    },
    installProgram: async (option, acceptTerms) => {
      await call('/api/program/install', { option, accept_terms: acceptTerms });
    },
    signIn: async (option, account, acceptTerms) => {
      await call('/api/signin', { option, account, accept_terms: acceptTerms });
    },
    signInCode: async (account, code) => {
      await call('/api/signin/code', { account, code });
    },
    cancelSignIn: async (account) => {
      await call('/api/signin/cancel', { account });
    },
    folders: async (path) => (await call('/api/folders', { path })) as Listing,
    finish: async () => {
      await call('/api/finish', {});
    },
    restart: async () => {
      await call('/api/restart', {});
    },
  };
}
