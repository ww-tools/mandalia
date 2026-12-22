// The one table of every user-visible string. Each view owns one file here (its words); this file only merges.
// A view agent adds keys in its own file and never edits another's. Keys start with the file's namespace.
import { advancedWords } from './advanced.ts';
import { aiWords } from './ai.ts';
import { appWords } from './app.ts';
import { errorWords } from './errors.ts';
import { extensionsWords } from './extensions.ts';
import { formatWords } from './format.ts';
import { homeWords } from './home.ts';
import { lookWords } from './look.ts';
import { projectsWords } from './projects.ts';
import { requestWords } from './request.ts';
import { settingsWords } from './settings.ts';
import { setupWords } from './setup.ts';
import { uiWords } from './ui.ts';

/** The files, with the namespace each one's keys must start with. The lints and a test read this. */
export const wordFiles = [
  { file: 'app.ts', prefix: 'app.', words: appWords },
  { file: 'format.ts', prefix: 'fmt.', words: formatWords },
  { file: 'ui.ts', prefix: 'ui.', words: uiWords },
  { file: 'errors.ts', prefix: 'error.', words: errorWords },
  { file: 'look.ts', prefix: 'look.', words: lookWords },
  { file: 'home.ts', prefix: 'home.', words: homeWords },
  { file: 'request.ts', prefix: 'request.', words: requestWords },
  { file: 'projects.ts', prefix: 'projects.', words: projectsWords },
  { file: 'settings.ts', prefix: 'settings.', words: settingsWords },
  { file: 'advanced.ts', prefix: 'advanced.', words: advancedWords },
  { file: 'setup.ts', prefix: 'setup.', words: setupWords },
  { file: 'ai.ts', prefix: 'ai.', words: aiWords },
  { file: 'extensions.ts', prefix: 'extensions.', words: extensionsWords },
] as const;

export const table = {
  ...appWords,
  ...formatWords,
  ...uiWords,
  ...errorWords,
  ...lookWords,
  ...homeWords,
  ...requestWords,
  ...projectsWords,
  ...settingsWords,
  ...advancedWords,
  ...setupWords,
  ...aiWords,
  ...extensionsWords,
} as const;
