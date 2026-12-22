import type { Personal, PersonalPatch } from './types.ts';

/** The personal settings with a change laid over them, section by section. */
export function mergePersonal(base: Personal, patch: PersonalPatch): Personal {
  return {
    you: { ...base.you, ...patch.you },
    look: { ...base.look, ...patch.look },
    notice: { ...base.notice, ...patch.notice },
    activity: { ...base.activity, ...patch.activity },
    home: { ...base.home, ...patch.home },
    formats: { ...base.formats, ...patch.formats },
  };
}
