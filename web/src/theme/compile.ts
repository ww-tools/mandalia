// Compiles a parsed theme pack to CSS custom properties and validates contrast.
// Pure: no imports, no DOM. The kernel compiles packs in Rust by the same rules;
// web/themes/README.md states them and web/themes/expected/ holds golden output.

export type Scheme = 'light' | 'dark';

export const COLOR_KEYS = [
  'surface_ground',
  'surface_panel',
  'surface_raised',
  'ink',
  'ink_muted',
  'line',
  'accent',
  'accent_ink',
  'focus',
  'status_ok',
  'status_warn',
  'status_danger',
  'status_info',
] as const;
export type ColorKey = (typeof COLOR_KEYS)[number];

export interface ThemePack {
  id: string;
  name: string;
  scheme: Scheme;
  brand: { product_name?: string; logo?: string; favicon?: string };
  color: Record<ColorKey, string>;
  extra: Record<string, string>;
  type: { family_ui: string; family_mono: string; size_base_px: number; scale: number };
  shape: { radius_px: number; border_px: number };
  space: { unit_px: number };
  motion: { duration_ms: number; reduce: 'respect' };
  copy: Record<string, string>;
}

export type ProblemKind = 'missing' | 'invalid' | 'contrast';

export interface PackProblem {
  kind: ProblemKind;
  /** The key path, for example `color.ink` or `extra.need`, or `a on b` for a contrast pair. */
  key: string;
  message: string;
  /** Measured ratio, rounded to two decimals; only on `contrast` problems. */
  ratio?: number;
  /** The ratio that was required; only on `contrast` problems. */
  required?: number;
}

export interface ContrastCheck {
  fg: string;
  bg: string;
  role: 'text' | 'boundary';
  required: number;
  ratio: number;
  pass: boolean;
}

export type CompileResult =
  | { ok: true; pack: ThemePack; css: string; checks: ContrastCheck[] }
  | { ok: false; problems: PackProblem[] };

const SCHEMES: readonly string[] = ['light', 'dark'];
const ID_RE = /^[a-z][a-z0-9-]*$/;

// ---------------------------------------------------------------- colours

interface Rgba {
  r: number;
  g: number;
  b: number;
  a: number;
}

/** Accepts #rgb, #rrggbb, #rrggbbaa and rgba(r, g, b, a) / rgb(r, g, b). Returns null otherwise. */
export function parseColour(text: string): Rgba | null {
  const s = text.trim().toLowerCase();
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/.exec(s);
  if (hex?.[1] !== undefined) {
    let h = hex[1];
    if (h.length === 3) h = h.replace(/./g, (c) => c + c);
    const n = (i: number): number => parseInt(h.slice(i, i + 2), 16);
    return { r: n(0), g: n(2), b: n(4), a: h.length === 8 ? n(6) / 255 : 1 };
  }
  const fn = /^rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*(?:,\s*(\d*\.?\d+)\s*)?\)$/.exec(s);
  if (fn?.[1] !== undefined && fn[2] !== undefined && fn[3] !== undefined) {
    const r = Number(fn[1]);
    const g = Number(fn[2]);
    const b = Number(fn[3]);
    const a = fn[4] === undefined ? 1 : Number(fn[4]);
    if (r > 255 || g > 255 || b > 255 || a > 1) return null;
    return { r, g, b, a };
  }
  return null;
}

function over(fg: Rgba, bg: Rgba): Rgba {
  const a = fg.a;
  return {
    r: fg.r * a + bg.r * (1 - a),
    g: fg.g * a + bg.g * (1 - a),
    b: fg.b * a + bg.b * (1 - a),
    a: 1,
  };
}

function channel(v: number): number {
  const c = v / 255;
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

export function luminance(c: Rgba): number {
  return 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b);
}

/** WCAG contrast ratio of `fg` over `bg`; a translucent `fg` is composited over `bg`, a translucent `bg` over `under`. */
export function contrastRatio(fg: Rgba, bg: Rgba, under?: Rgba): number {
  const solidBg = bg.a < 1 && under !== undefined ? over(bg, under) : bg;
  const solidFg = fg.a < 1 ? over(fg, solidBg) : fg;
  const l1 = luminance(solidFg);
  const l2 = luminance(solidBg);
  const hi = Math.max(l1, l2);
  const lo = Math.min(l1, l2);
  return (hi + 0.05) / (lo + 0.05);
}

export function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

// ---------------------------------------------------------------- the checks

interface CheckSpec {
  fg: string;
  bg: string;
  /** The colour a translucent `bg` is laid over. */
  under?: string;
  role: 'text' | 'boundary';
  required: number;
}

const GROUND = 'color.surface_ground';
const PANEL = 'color.surface_panel';
const RAISED = 'color.surface_raised';
const SURFACES = [GROUND, PANEL, RAISED];

/** The checks of spec 05 section 3, then the checks the chosen look adds for its extra colours. */
export function checkSpecs(extraKeys: readonly string[]): CheckSpec[] {
  const out: CheckSpec[] = [];
  for (const bg of SURFACES) {
    out.push({ fg: 'color.ink', bg, role: 'text', required: 4.5 });
    out.push({ fg: 'color.ink_muted', bg, role: 'text', required: 4.5 });
  }
  out.push({ fg: 'color.accent_ink', bg: 'color.accent', role: 'text', required: 4.5 });
  // A rule or a border sits on the ground or the Activity page; the focus ring may also sit on a field.
  for (const fg of ['line', 'status_ok', 'status_warn', 'status_danger', 'status_info']) {
    for (const bg of [GROUND, PANEL]) out.push({ fg: `color.${fg}`, bg, role: 'boundary', required: 3 });
  }
  for (const bg of SURFACES) out.push({ fg: 'color.focus', bg, role: 'boundary', required: 3 });
  const has = (k: string): boolean => extraKeys.includes(k);
  const text = (fg: string, bg: string, under?: string): void => {
    out.push(under === undefined ? { fg, bg, role: 'text', required: 4.5 } : { fg, bg, under, role: 'text', required: 4.5 });
  };
  // Words in the warm and the cool state colours sit on the ground, the Activity page and the needs-you box.
  for (const fg of ['color.status_warn', 'color.status_info']) {
    for (const bg of [GROUND, PANEL]) text(fg, bg);
  }
  if (has('need')) {
    for (const fg of ['color.ink', 'color.ink_muted', 'color.status_warn', 'color.status_info']) text(fg, 'extra.need');
  }
  if (has('btn_2')) text('color.ink', 'extra.btn_2', GROUND);
  if (has('plain_hover')) text('color.ink', 'extra.plain_hover');
  if (has('btn_hover')) text('color.accent_ink', 'extra.btn_hover');
  if (has('need_btn') && has('need')) text('color.ink', 'extra.need_btn', 'extra.need');
  if (has('need_hover')) text('color.ink', 'extra.need_hover');
  if (has('tab')) text('color.ink', 'extra.tab');
  if (has('tab_hover')) {
    text('color.ink', 'extra.tab_hover');
    text('color.ink_muted', 'extra.tab_hover');
  }
  return out;
}

// ---------------------------------------------------------------- parsing and validation

type Raw = Record<string, unknown>;

function isRecord(v: unknown): v is Raw {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

function section(raw: Raw, name: string, problems: PackProblem[]): Raw {
  const v = raw[name];
  if (v === undefined) {
    problems.push({ kind: 'missing', key: name, message: `The [${name}] table is missing.` });
    return {};
  }
  if (!isRecord(v)) {
    problems.push({ kind: 'invalid', key: name, message: `[${name}] must be a table.` });
    return {};
  }
  return v;
}

function str(t: Raw, path: string, key: string, problems: PackProblem[]): string {
  const p = path === '' ? key : `${path}.${key}`;
  const v = t[key];
  if (v === undefined) {
    problems.push({ kind: 'missing', key: p, message: `${p} is required.` });
    return '';
  }
  if (typeof v !== 'string' || v.trim() === '') {
    problems.push({ kind: 'invalid', key: p, message: `${p} must be a non-empty string.` });
    return '';
  }
  return v.trim();
}

function num(t: Raw, path: string, key: string, min: number, max: number, problems: PackProblem[]): number {
  const p = path === '' ? key : `${path}.${key}`;
  const v = t[key];
  if (v === undefined) {
    problems.push({ kind: 'missing', key: p, message: `${p} is required.` });
    return min;
  }
  if (typeof v !== 'number' || !Number.isFinite(v) || v < min || v > max) {
    problems.push({ kind: 'invalid', key: p, message: `${p} must be a number from ${min} to ${max}.` });
    return min;
  }
  return v;
}

function colour(value: string, path: string, problems: PackProblem[]): string {
  if (value === '') return '';
  if (parseColour(value) === null) {
    problems.push({ kind: 'invalid', key: path, message: `${path} is not a colour: use #rgb, #rrggbb, #rrggbbaa or rgba(r, g, b, a).` });
  }
  return value;
}

/** Reads a parsed TOML document into a pack. Collects every problem; never throws. */
export function readPack(rawValue: unknown): { pack: ThemePack | null; problems: PackProblem[] } {
  const problems: PackProblem[] = [];
  if (!isRecord(rawValue)) {
    return { pack: null, problems: [{ kind: 'invalid', key: '', message: 'The pack is not a table.' }] };
  }
  const raw = rawValue;
  const id = str(raw, '', 'id', problems);
  if (id !== '' && !ID_RE.test(id)) problems.push({ kind: 'invalid', key: 'id', message: 'id must be lowercase letters, digits and hyphens.' });
  const name = str(raw, '', 'name', problems);
  const schemeRaw = str(raw, '', 'scheme', problems);
  if (schemeRaw !== '' && !SCHEMES.includes(schemeRaw)) problems.push({ kind: 'invalid', key: 'scheme', message: 'scheme must be light or dark.' });

  const brandT = raw['brand'] === undefined ? {} : section(raw, 'brand', problems);
  const brand: ThemePack['brand'] = {};
  for (const k of ['product_name', 'logo', 'favicon'] as const) {
    const v = brandT[k];
    if (typeof v === 'string') brand[k] = v;
    else if (v !== undefined) problems.push({ kind: 'invalid', key: `brand.${k}`, message: `brand.${k} must be a string.` });
  }

  const colorT = section(raw, 'color', problems);
  const color = {} as Record<ColorKey, string>;
  for (const k of COLOR_KEYS) color[k] = colour(str(colorT, 'color', k, problems), `color.${k}`, problems);
  for (const k of Object.keys(colorT)) {
    if (!(COLOR_KEYS as readonly string[]).includes(k)) problems.push({ kind: 'invalid', key: `color.${k}`, message: `color.${k} is not a known key. Optional colours go in [extra].` });
  }
  for (const k of COLOR_KEYS) {
    if (parseColour(color[k]) !== null && (parseColour(color[k])?.a ?? 1) < 1) {
      problems.push({ kind: 'invalid', key: `color.${k}`, message: `color.${k} must be opaque.` });
    }
  }

  const extra: Record<string, string> = {};
  if (raw['extra'] !== undefined) {
    const extraT = section(raw, 'extra', problems);
    for (const k of Object.keys(extraT).sort()) {
      if (!/^[a-z][a-z0-9_]*$/.test(k)) problems.push({ kind: 'invalid', key: `extra.${k}`, message: `extra.${k} is not a valid name.` });
      else if ((COLOR_KEYS as readonly string[]).includes(k)) problems.push({ kind: 'invalid', key: `extra.${k}`, message: `extra.${k} repeats a required colour.` });
      extra[k] = colour(str(extraT, 'extra', k, problems), `extra.${k}`, problems);
    }
  }

  const typeT = section(raw, 'type', problems);
  const type = {
    family_ui: str(typeT, 'type', 'family_ui', problems),
    family_mono: str(typeT, 'type', 'family_mono', problems),
    size_base_px: num(typeT, 'type', 'size_base_px', 10, 40, problems),
    scale: num(typeT, 'type', 'scale', 1, 2, problems),
  };
  const shapeT = section(raw, 'shape', problems);
  const shape = { radius_px: num(shapeT, 'shape', 'radius_px', 0, 32, problems), border_px: num(shapeT, 'shape', 'border_px', 0, 8, problems) };
  const spaceT = section(raw, 'space', problems);
  const space = { unit_px: num(spaceT, 'space', 'unit_px', 1, 16, problems) };
  const motionT = section(raw, 'motion', problems);
  const motion = { duration_ms: num(motionT, 'motion', 'duration_ms', 0, 2000, problems), reduce: 'respect' as const };
  if (motionT['reduce'] !== 'respect') problems.push({ kind: motionT['reduce'] === undefined ? 'missing' : 'invalid', key: 'motion.reduce', message: 'motion.reduce must be "respect".' });

  const copy: Record<string, string> = {};
  if (raw['copy'] !== undefined) {
    const copyT = section(raw, 'copy', problems);
    for (const k of Object.keys(copyT).sort()) {
      const v = copyT[k];
      if (typeof v === 'string') copy[k] = v;
      else problems.push({ kind: 'invalid', key: `copy.${k}`, message: `copy.${k} must be a string.` });
    }
  }

  if (problems.length > 0) return { pack: null, problems };
  return {
    pack: { id, name, scheme: schemeRaw as Scheme, brand, color, extra, type, shape, space, motion, copy },
    problems,
  };
}

function colourAt(pack: ThemePack, path: string): Rgba {
  const [sec, key] = path.split('.');
  const v = sec === 'extra' ? pack.extra[key ?? ''] : pack.color[(key ?? '') as ColorKey];
  return parseColour(v ?? '') ?? { r: 0, g: 0, b: 0, a: 1 };
}

/** Measures every check of the pack. */
export function measure(pack: ThemePack): ContrastCheck[] {
  return checkSpecs(Object.keys(pack.extra)).map((c) => {
    const under = c.under === undefined ? undefined : colourAt(pack, c.under);
    const ratio = contrastRatio(colourAt(pack, c.fg), colourAt(pack, c.bg), under ?? colourAt(pack, GROUND));
    return { fg: c.fg, bg: c.bg, role: c.role, required: c.required, ratio: round2(ratio), pass: ratio >= c.required };
  });
}

// ---------------------------------------------------------------- CSS

const hyphen = (k: string): string => k.replace(/_/g, '-');

function fmt(n: number): string {
  return String(n);
}

/** The CSS text the kernel serves at /theme/<id>.css. Deterministic; see themes/README.md. */
export function toCss(pack: ThemePack): string {
  const lines: string[] = [];
  const set = (name: string, value: string): void => {
    lines.push(`  --ui-${name}: ${value};`);
  };
  lines.push(`/* mandalia theme pack: ${pack.id} (${pack.scheme}) */`);
  lines.push(':root {');
  lines.push(`  color-scheme: ${pack.scheme};`);
  for (const k of COLOR_KEYS) set(hyphen(k), pack.color[k]);
  for (const k of Object.keys(pack.extra).sort()) set(hyphen(k), pack.extra[k] ?? '');
  set('family-ui', pack.type.family_ui);
  set('family-mono', pack.type.family_mono);
  set('size-base', `${fmt(pack.type.size_base_px)}px`);
  set('scale', fmt(pack.type.scale));
  set('radius', `${fmt(pack.shape.radius_px)}px`);
  set('border', `${fmt(pack.shape.border_px)}px`);
  set('space', `${fmt(pack.space.unit_px)}px`);
  set('duration', `${fmt(pack.motion.duration_ms)}ms`);
  set('motion-reduce', pack.motion.reduce);
  lines.push('}');
  return lines.join('\n') + '\n';
}

/** Validates and compiles a parsed pack. A pack that fails is not loaded; every problem is returned. */
export function compilePack(raw: unknown): CompileResult {
  const { pack, problems } = readPack(raw);
  if (pack === null) return { ok: false, problems };
  const checks = measure(pack);
  const failures: PackProblem[] = checks
    .filter((c) => !c.pass)
    .map((c) => ({
      kind: 'contrast' as const,
      key: `${c.fg} on ${c.bg}`,
      message: `${c.fg} on ${c.bg} measures ${c.ratio.toFixed(2)}:1; ${c.required}:1 is required.`,
      ratio: c.ratio,
      required: c.required,
    }));
  if (failures.length > 0) return { ok: false, problems: failures };
  return { ok: true, pack, css: toCss(pack), checks };
}
