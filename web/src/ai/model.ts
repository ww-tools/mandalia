// What the AI connection needs, whoever answers it: the kernel (Settings) or the setup program (setup).
import type { ProgramState, SignInState } from '../api/types.ts';

export interface AiOption {
  id: string;
  name: string;
  /** One line under the name. */
  effect: string;
  /** How to get what it asks for; empty when there is nothing to say. */
  how: string;
  recommended: boolean;
  unavailable: string | null;
  terms: { note: string; link: string | null } | null;
  /** Signs in with the vendor's own program; otherwise it takes a key. */
  signIn: boolean;
  keyLabel: string;
  program: string | null;
}

export interface AiState {
  programs: ProgramState[];
  signIns: SignInState[];
  /** A look at this is still being read. */
  reading?: boolean;
}

export interface KeyFailure {
  why: 'wrong_key' | 'no_model_access' | 'no_connection' | 'other';
  /** Shown when `why` is `other`. */
  message: string;
}

export interface AiActions {
  /** Null when the key was accepted and stored. */
  addKey: (option: string, key: string, acceptTerms: boolean) => Promise<KeyFailure | null>;
  install: (option: string, acceptTerms: boolean) => Promise<void>;
  signIn: (option: string, acceptTerms: boolean, account: string | undefined) => Promise<void>;
  sendCode: (account: string, code: string) => Promise<void>;
  cancelSignIn: (account: string) => Promise<void>;
  /** Reads the state again. */
  refresh: () => void;
}

/** Whether something is going on that the page should keep looking at. */
export function underWay(state: AiState): boolean {
  return state.programs.some((p) => p.state === 'installing') || state.signIns.some((s) => s.state === 'starting' || s.state === 'waiting' || s.state === 'checking');
}
