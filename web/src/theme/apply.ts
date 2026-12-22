// Turns the person's look into what the page wears: one pack stylesheet and a few data attributes on <html>.
// Pure helpers plus one function that touches the document. No restart, no confirmation (spec 10 section 3.7).
import type { Personal } from '../api/types.ts';
import { builtinPack, isColourSet, packId } from './packs.ts';

export type Look = Personal['look'];

export const DEFAULT_LOOK: Look = {
  colours: 'pink-and-cream',
  light: 'system',
  typefaces: 'averia',
  text_size: 'regular',
  rows: 'roomy',
  movement: 'system',
  contrast: 'usual',
  paper_grain: true,
};

const SIZE: Record<Look['text_size'], string> = { small: 's', regular: 'm', large: 'l', largest: 'xl' };

export function resolveMode(light: Look['light'], systemDark: boolean): 'day' | 'eve' {
  if (light === 'day') return 'day';
  if (light === 'lamplight') return 'eve';
  return systemDark ? 'eve' : 'day';
}

export function lookAttributes(look: Look, systemDark: boolean): Record<string, string> {
  return {
    'data-mode': resolveMode(look.light, systemDark),
    'data-type': look.typefaces,
    'data-size': SIZE[look.text_size],
    'data-rows': look.rows,
    'data-motion': look.movement,
    'data-contrast': look.contrast,
    'data-grain': look.paper_grain ? 'on' : 'off',
  };
}

/** The CSS of the pack to wear: a built-in set by id, or the kernel's own stylesheet for a pack the person added. */
export function packFor(look: Look, systemDark: boolean): { id: string; css: string | null } {
  const mode = resolveMode(look.light, systemDark);
  const id = isColourSet(look.colours) ? packId(look.colours, mode) : look.colours;
  const built = builtinPack(id);
  if (built?.ok === true) return { id, css: built.css };
  if (built === undefined && !isColourSet(look.colours)) return { id, css: null };
  const fallback = builtinPack(packId('pink-and-cream', mode));
  return { id: packId('pink-and-cream', mode), css: fallback?.ok === true ? fallback.css : null };
}

const STYLE_ID = 'ui-pack';

export function applyLook(doc: Document, look: Look, systemDark: boolean, customCss?: string): void {
  const root = doc.documentElement;
  for (const [k, v] of Object.entries(lookAttributes(look, systemDark))) root.setAttribute(k, v);
  const pack = packFor(look, systemDark);
  const css = pack.css ?? customCss ?? '';
  let style = doc.getElementById(STYLE_ID);
  if (style === null) {
    style = doc.createElement('style');
    style.id = STYLE_ID;
    doc.head.appendChild(style);
  }
  if (style.textContent !== css) style.textContent = css;
  root.setAttribute('data-pack', pack.id);
}
