// Every error code has three-part text in the words table (U4): what happened, what it means, a fix button.
import { hasWord, tk } from '../words/index.ts';
import type { WordKey } from '../words/index.ts';
import { ERROR_CODES } from './types.ts';
import type { ApiErrorBody, ErrorCode, Problem } from './types.ts';

/** What the Fix button does. The ErrorState component wires each one. */
export type FixAction = 'retry' | 'reload' | 'go_home' | 'resume' | 'dismiss' | 'repair';

interface ErrorText {
  happened: WordKey;
  means: WordKey;
  fix: { label: WordKey; action: FixAction } | null;
}

/** `Record<ErrorCode, ...>`: adding a code to ERROR_CODES without text here does not compile. */
export const ERROR_TEXT: Record<ErrorCode, ErrorText> = {
  not_signed_in: { happened: 'error.not_signed_in.happened', means: 'error.not_signed_in.means', fix: { label: 'error.not_signed_in.fix', action: 'reload' } },
  forbidden: { happened: 'error.forbidden.happened', means: 'error.forbidden.means', fix: { label: 'error.forbidden.fix', action: 'go_home' } },
  not_found: { happened: 'error.not_found.happened', means: 'error.not_found.means', fix: { label: 'error.not_found.fix', action: 'go_home' } },
  conflict: { happened: 'error.conflict.happened', means: 'error.conflict.means', fix: { label: 'error.conflict.fix', action: 'reload' } },
  config_changed: { happened: 'error.config_changed.happened', means: 'error.config_changed.means', fix: { label: 'error.config_changed.fix', action: 'reload' } },
  validation_failed: { happened: 'error.validation_failed.happened', means: 'error.validation_failed.means', fix: null },
  bad_request: { happened: 'error.bad_request.happened', means: 'error.bad_request.means', fix: { label: 'error.bad_request.fix', action: 'retry' } },
  kernel_unreachable: { happened: 'error.kernel_unreachable.happened', means: 'error.kernel_unreachable.means', fix: { label: 'error.kernel_unreachable.fix', action: 'retry' } },
  kernel_not_ready: { happened: 'error.kernel_not_ready.happened', means: 'error.kernel_not_ready.means', fix: { label: 'error.kernel_not_ready.fix', action: 'retry' } },
  server_error: { happened: 'error.server_error.happened', means: 'error.server_error.means', fix: { label: 'error.server_error.fix', action: 'retry' } },
  paused: { happened: 'error.paused.happened', means: 'error.paused.means', fix: { label: 'error.paused.fix', action: 'resume' } },
  duplicate_request: { happened: 'error.duplicate_request.happened', means: 'error.duplicate_request.means', fix: null },
  draft_failed: { happened: 'error.draft_failed.happened', means: 'error.draft_failed.means', fix: { label: 'error.draft_failed.fix', action: 'retry' } },
  folder_missing: { happened: 'error.folder_missing.happened', means: 'error.folder_missing.means', fix: { label: 'error.folder_missing.fix', action: 'dismiss' } },
  folder_not_allowed: { happened: 'error.folder_not_allowed.happened', means: 'error.folder_not_allowed.means', fix: { label: 'error.folder_not_allowed.fix', action: 'dismiss' } },
  project_exists: { happened: 'error.project_exists.happened', means: 'error.project_exists.means', fix: { label: 'error.project_exists.fix', action: 'dismiss' } },
  address_unreachable: { happened: 'error.address_unreachable.happened', means: 'error.address_unreachable.means', fix: { label: 'error.address_unreachable.fix', action: 'retry' } },
  onboard_failed: { happened: 'error.onboard_failed.happened', means: 'error.onboard_failed.means', fix: { label: 'error.onboard_failed.fix', action: 'retry' } },
  key_refused: { happened: 'error.key_refused.happened', means: 'error.key_refused.means', fix: { label: 'error.key_refused.fix', action: 'dismiss' } },
  no_model_access: { happened: 'error.no_model_access.happened', means: 'error.no_model_access.means', fix: { label: 'error.no_model_access.fix', action: 'dismiss' } },
  no_connection: { happened: 'error.no_connection.happened', means: 'error.no_connection.means', fix: { label: 'error.no_connection.fix', action: 'retry' } },
  code_not_copied: { happened: 'error.code_not_copied.happened', means: 'error.code_not_copied.means', fix: { label: 'error.code_not_copied.fix', action: 'dismiss' } },
  not_available_yet: { happened: 'error.not_available_yet.happened', means: 'error.not_available_yet.means', fix: { label: 'error.not_available_yet.fix', action: 'dismiss' } },
  busy: { happened: 'error.busy.happened', means: 'error.busy.means', fix: { label: 'error.busy.fix', action: 'retry' } },
  setup_step_failed: { happened: 'error.setup_step_failed.happened', means: 'error.setup_step_failed.means', fix: { label: 'error.setup_step_failed.fix', action: 'retry' } },
  upgrade_refused: { happened: 'error.upgrade_refused.happened', means: 'error.upgrade_refused.means', fix: { label: 'error.upgrade_refused.fix', action: 'dismiss' } },
  backup_failed: { happened: 'error.backup_failed.happened', means: 'error.backup_failed.means', fix: { label: 'error.backup_failed.fix', action: 'retry' } },
  restore_failed: { happened: 'error.restore_failed.happened', means: 'error.restore_failed.means', fix: { label: 'error.restore_failed.fix', action: 'retry' } },
  module_failed: { happened: 'error.module_failed.happened', means: 'error.module_failed.means', fix: { label: 'error.module_failed.fix', action: 'retry' } },
  unknown_error: { happened: 'error.unknown_error.happened', means: 'error.unknown_error.means', fix: { label: 'error.unknown_error.fix', action: 'retry' } },
};

function isErrorCode(code: string): code is ErrorCode {
  return (ERROR_CODES as readonly string[]).includes(code);
}

interface ErrorView {
  code: ErrorCode;
  happened: string;
  means: string;
  fix: { label: string; action: FixAction } | null;
}

/** The three-part text for a code. A code this interface does not know is shown as `unknown_error`. */
export function describeError(code: string): ErrorView {
  const known = isErrorCode(code) ? code : 'unknown_error';
  const text = ERROR_TEXT[known];
  return {
    code: known,
    happened: tk(text.happened),
    means: tk(text.means),
    fix: text.fix === null ? null : { label: tk(text.fix.label), action: text.fix.action },
  };
}

/**
 * Codes that lack any of their text. `./check` fails on a non-empty list (U4). The `table` argument lets a test
 * prove the check itself works by passing a code that has none.
 */
export function missingErrorText(
  codes: readonly string[] = ERROR_CODES,
  text: Readonly<Record<string, ErrorText | undefined>> = ERROR_TEXT,
  has: (key: string) => boolean = hasWord,
): string[] {
  return codes.filter((code) => {
    const e = text[code];
    if (e === undefined) return true;
    return !(has(e.happened) && has(e.means) && (e.fix === null || has(e.fix.label)));
  });
}

/** What the client throws. */
export class ApiRequestError extends Error {
  readonly status: number;
  readonly code: ErrorCode;
  /** The code as the server sent it, which may be one this interface does not know. */
  readonly serverCode: string;
  readonly problems: Problem[];

  constructor(status: number, body: ApiErrorBody, problems: Problem[] = []) {
    super(body.message);
    this.name = 'ApiRequestError';
    this.status = status;
    this.serverCode = body.code;
    this.code = isErrorCode(body.code) ? body.code : 'unknown_error';
    this.problems = problems;
  }
}

export function toApiError(e: unknown): ApiRequestError {
  if (e instanceof ApiRequestError) return e;
  const message = e instanceof Error ? e.message : 'Unknown error';
  return new ApiRequestError(0, { code: 'unknown_error', message });
}
