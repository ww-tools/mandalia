// Extensions: modules that add a page, a panel or a section (spec 05 section 2). Only the error card has words of its own;
// a module brings its own labels.
import { s } from './define.ts';

export const extensionsWords = {
  'extensions.error.title': s('The module {name} stopped'),
  'extensions.error.means': s('This part of the page is not shown. The rest of mandalia works as usual.'),
  'extensions.error.fix': s('Try again'),
  'extensions.error.details': s('Details'),
  'extensions.page.missing': s('There is no such module page.'),
  'extensions.page.missing_button': s('Go to Home'),
  'extensions.nav_label': s('Modules'),
} as const;
