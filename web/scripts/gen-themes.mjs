// Writes the twelve built-in theme packs (web/themes/<set>-<day|lamplight>.toml) from the owner's
// drawn tokens (web/themes/source/tokens.css). `--check` fails when a file differs.
import { mkdirSync, readFileSync, writeFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const check = process.argv.includes('--check');

export const SETS = [
  { id: 'pink-and-cream', code: 'pink', name: 'Pink and cream' },
  { id: 'gold-and-rose', code: 'gold', name: 'Gold and rose' },
  { id: 'strawberries-and-cream', code: 'berry', name: 'Strawberries and cream' },
  { id: 'sage-and-cream', code: 'sage', name: 'Sage and cream' },
  { id: 'plum-and-blush', code: 'plum', name: 'Plum and blush' },
  { id: 'linen-and-ink', code: 'linen', name: 'Linen and ink' },
];

const css = readFileSync(join(root, 'themes/source/tokens.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
const blocks = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({ sel: m[1].trim(), body: m[2] }));
function vars(sel) {
  const b = blocks.find((x) => x.sel === sel);
  if (!b) throw new Error(`no block for ${sel}`);
  const out = {};
  for (const m of (b.body + ";").matchAll(/--([a-z0-9-]+)\s*:\s*([^;]+);/g)) out[m[1]] = m[2].trim();
  return out;
}

// Hover fills that the drawings give and that measure under 4.5:1 for the words on them (spec 05 section 3).
// Each is darkened by the smallest step that passes; the drawn value is kept in the note.
const ADJUST = {
  'gold-and-rose-lamplight:need_hover': ['#7e6533', 'drawn #856a36 measured 4.18:1 with the ink on it'],
  'linen-and-ink-lamplight:need_hover': ['#746652', 'drawn #7a6b56 measured 4.23:1 with the ink on it'],
  'sage-and-cream-lamplight:need_hover': ['#5f6d4d', 'drawn #647351 measured 4.18:1 with the ink on it'],
  'linen-and-ink-day:btn_hover': ['#776e67', 'drawn #80766f measured 4.03:1 with the words on it'],
};

function pack(set, mode) {
  const day = set.code === 'pink' ? vars(':root, [data-theme="pink"]') : vars(`[data-theme="${set.code}"]`);
  const eve = vars(`[data-theme="${set.code}"][data-mode="eve"]`);
  const v = mode === 'day' ? day : { ...day, ...eve };
  const need = (k) => {
    if (v[k] === undefined) throw new Error(`${set.id} ${mode}: missing --${k}`);
    return v[k];
  };
  const q = (s) => JSON.stringify(s);
  const id = `${set.id}-${mode === 'day' ? 'day' : 'lamplight'}`;
  const L = [];
  L.push(`# Built-in theme pack: ${set.name}, ${mode === 'day' ? 'by day' : 'by lamplight'}.`);
  L.push('# Written by scripts/gen-themes.mjs from the owner\'s drawn tokens (themes/source/tokens.css).');
  L.push('# Format: themes/README.md (spec 05 section 3, plus the optional [extra] table of named colours).');
  L.push(`id = ${q(id)}`);
  L.push(`name = ${q(`${set.name}, ${mode === 'day' ? 'by day' : 'by lamplight'}`)}`);
  L.push(`scheme = ${q(mode === 'day' ? 'light' : 'dark')}`);
  L.push('');
  L.push('[brand]');
  L.push('product_name = "mandalia"');
  L.push('');
  L.push('[color]');
  const color = [
    ['surface_ground', 'ground'], ['surface_panel', 'aside'], ['surface_raised', 'field'],
    ['ink', 'ink'], ['ink_muted', 'soft'], ['line', 'rule-2'], ['accent', 'btn'], ['accent_ink', 'on-btn'],
    ['focus', 'line'], ['status_ok', 'leaf-text'], ['status_warn', 'accent-text'],
    ['status_danger', 'accent-text'], ['status_info', 'cold'],
  ];
  for (const [k, src] of color) L.push(`${k} = ${q(need(src))}`);
  L.push('');
  L.push('[extra]');
  const extra = [
    ['btn_2', 'btn-2'], ['btn_hover', 'btn-hover'], ['mark_gold', 'mark-gold'], ['mark_leaf', 'mark-leaf'],
    ['mark_wash_deep', 'mark-wash-deep'], ['mark_wash_light', 'mark-wash-light'], ['margin', 'margin'],
    ['need', 'need'], ['need_btn', 'need-btn'], ['need_hover', 'need-hover'], ['need_rule', 'need-rule'],
    ['plain_hover', 'plain-hover'], ['rule', 'rule'], ['sheet', 'sheet'], ['tab', 'tab'], ['tab_hover', 'tab-hover'],
  ];
  const notes = [];
  for (const [k, src] of extra) {
    const adj = ADJUST[`${id}:${k}`];
    if (adj) notes.push(`# ${k} adjusted: ${adj[1]}.`);
    L.push(`${k} = ${q(adj ? adj[0] : need(src))}`);
  }
  if (notes.length) L.splice(L.indexOf('[extra]') + 1, 0, ...notes);
  L.push('');
  L.push('[type]');
  L.push('family_ui = "\'Averia Sans Libre\', \'Segoe UI\', \'Trebuchet MS\', sans-serif"');
  L.push('family_mono = "\'Courier Prime\', \'Courier New\', monospace"');
  L.push('size_base_px = 16');
  L.push('scale = 1.2');
  L.push('');
  L.push('[shape]');
  L.push('radius_px = 5');
  L.push('border_px = 1');
  L.push('');
  L.push('[space]');
  L.push('unit_px = 4');
  L.push('');
  L.push('[motion]');
  L.push('duration_ms = 120');
  L.push('reduce = "respect"');
  L.push('');
  return { id, text: L.join('\n') };
}

let stale = 0;
for (const set of SETS) {
  for (const mode of ['day', 'eve']) {
    const { id, text } = pack(set, mode);
    const file = join(root, 'themes', `${id}.toml`);
    if (check) {
      if (!existsSync(file) || readFileSync(file, 'utf8') !== text) {
        console.error(`stale: themes/${id}.toml (run: npm run gen)`);
        stale++;
      }
    } else {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, text);
    }
  }
}
if (stale > 0) process.exit(1);
if (!check) console.log('wrote 12 theme packs');
