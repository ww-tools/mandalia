// Short forms of times and amounts, for entries and the status line.
import { s } from './define.ts';

export const formatWords = {
  'fmt.just_now': s('just now'),
  'fmt.minutes': s('{n} min'),
  'fmt.hours': s('{n} h'),
  'fmt.days': s('{n} d'),
  'fmt.since': s('since {time}'),
  'fmt.unknown': s('unknown'),
  'fmt.at_least': s('at least {amount}'),
} as const;
