# Theme packs

A theme pack is one TOML file that gives the interface its colours (and, optionally, its brand and a few
words). This is the format that spec 05 section 3 names, plus one optional table, `[extra]`. The kernel
compiles packs in Rust; `src/theme/compile.ts` compiles the same packs in the browser and in the tests. This file
states the rules exactly so that the two can match. `themes/expected/` holds the golden output both must produce.

There are twelve built-in packs: six colour sets, each by day and by lamplight.

    pink-and-cream   gold-and-rose   strawberries-and-cream   sage-and-cream   plum-and-blush   linen-and-ink

The file for a set is `<set>-day.toml` or `<set>-lamplight.toml`, and its `id` is the file name without `.toml`.
The built-in files are written by `scripts/gen-themes.mjs` from the owner's drawn tokens (`themes/source/tokens.css`).
Run `npm run gen` after changing either; `npm run check` fails when a generated file is out of date.

## The format

    id     = "pink-and-cream-day"        # required; lowercase letters, digits, hyphens; starts with a letter
    name   = "Pink and cream, by day"    # required; non-empty
    scheme = "light"                     # required; "light" or "dark" (sets color-scheme)

    [brand]                              # optional table
    product_name = "mandalia"            # optional strings: product_name, logo, favicon
    logo         = "logo.svg"
    favicon      = "favicon.svg"

    [color]                              # required; exactly these 13 keys, each an OPAQUE colour
    surface_ground, surface_panel, surface_raised, ink, ink_muted, line,
    accent, accent_ink, focus, status_ok, status_warn, status_danger, status_info

    [extra]                              # optional; any number of further colours, names a-z 0-9 _
    need = "#fde4ea"                     # may be translucent: rgba(...) or #rrggbbaa

    [type]                               # required
    family_ui = "'Averia Sans Libre', sans-serif"   # non-empty string, used as written
    family_mono = "'Courier Prime', monospace"      # non-empty string, used as written
    size_base_px = 16                    # number, 10 to 40
    scale = 1.2                          # number, 1 to 2

    [shape]                              # required
    radius_px = 5                        # number, 0 to 32
    border_px = 1                        # number, 0 to 8

    [space]                              # required
    unit_px = 4                          # number, 1 to 16

    [motion]                             # required
    duration_ms = 120                    # number, 0 to 2000
    reduce = "respect"                   # must be "respect": a pack cannot override reduced motion

    [copy]                               # optional; string overrides of the words table
    home_need_approve = "Yes, go"        # key is a word key, or a word key with dots written as underscores

A colour is `#rgb`, `#rrggbb`, `#rrggbbaa` or `rgb(r, g, b)` / `rgba(r, g, b, a)` with r, g, b in 0 to 255 and
a in 0 to 1. Anything else is "invalid". `[color]` values must be opaque; `[extra]` values may be translucent.
An unknown key in `[color]` is invalid (an optional colour belongs in `[extra]`); `[extra]` may not repeat a
`[color]` key. Unknown tables and unknown keys in the other tables are ignored. A pack that has any problem is
not loaded; all its problems are reported together, each with a key path and a sentence.

`[copy]` is applied by the interface (`setCopy` in `src/words/index.ts`), not by the compiler: an override whose
`{placeholders}` differ from the original is ignored, because it could not be filled in.

## What `[extra]` is for

The chosen look needs colours that the 13 required keys do not name: the pink needs-you box, button tints, hover
colours, the margin line, the tab highlighter, the mark's washes. The built-in packs carry them in `[extra]`;
a pack that omits one gets no check for it, and the interface has no fallback for it yet: a custom pack should copy all of them from a built-in pack and change the values. The names the
interface reads are: `btn_2 btn_hover need need_btn need_hover need_rule plain_hover rule sheet tab tab_hover
margin mark_gold mark_leaf mark_wash_deep mark_wash_light`.

## What a pack compiles to

The kernel serves `GET /theme/<id>.css`. The text is exactly this, for the keys in the order shown, with a
trailing newline and no other whitespace changes:

    /* mandalia theme pack: <id> (<scheme>) */
    :root {
      color-scheme: <scheme>;
      --ui-<key with _ as ->: <value as written>;      one line per [color] key, in the order of the list above
      --ui-<key with _ as ->: <value as written>;      one line per [extra] key, sorted by name (byte order)
      --ui-family-ui: <family_ui>;
      --ui-family-mono: <family_mono>;
      --ui-size-base: <size_base_px>px;
      --ui-scale: <scale>;
      --ui-radius: <radius_px>px;
      --ui-border: <border_px>px;
      --ui-space: <unit_px>px;
      --ui-duration: <duration_ms>ms;
      --ui-motion-reduce: respect;
    }

Numbers are written the way JavaScript writes them: `16`, `1.2`, `0.5`; no trailing zeros, no exponent for these
ranges. Colour and string values are copied as written (trimmed), not normalised. `[brand]` and `[copy]` do not
appear in the CSS.

## The contrast rules

Contrast is the WCAG 2 ratio, `(L1 + 0.05) / (L2 + 0.05)` with L the relative luminance of the sRGB colour,
the lighter colour first. A translucent background is laid over the pack's `surface_ground` in sRGB first (the
`under` column), without gamma conversion, and the ratio is measured against the result. The ratio is measured
unrounded and compared with the requirement unrounded; for reporting it is rounded to two decimals. A pack is refused
when any check measures less than its requirement, and the refusal names the pair and the rounded ratio:

    color.ink_muted on color.surface_ground measures 1.61:1; 4.5:1 is required.

The checks (fg on bg, requirement, `under` where there is one):

| text, 4.5:1 | on |
|---|---|
| `ink`, `ink_muted` | `surface_ground`, `surface_panel`, `surface_raised` |
| `accent_ink` | `accent` |
| `status_warn`, `status_info` | `surface_ground`, `surface_panel` |
| `ink`, `ink_muted`, `status_warn`, `status_info` | `extra.need` (only when `need` is present) |
| `ink` | `extra.btn_2` over the ground; `extra.plain_hover`; `extra.need_hover`; `extra.tab`; `extra.tab_hover` |
| `ink_muted` | `extra.tab_hover` |
| `accent_ink` | `extra.btn_hover` |
| `ink` | `extra.need_btn` over `extra.need` |

| boundary, 3:1 | on |
|---|---|
| `line`, `status_ok`, `status_warn`, `status_danger`, `status_info` | `surface_ground`, `surface_panel` |
| `focus` | `surface_ground`, `surface_panel`, `surface_raised` |

An `[extra]` check applies only when its key is present. The golden files record every measured ratio; a Rust
implementation passes when its ratios equal them within 0.01 and its pass or fail answers are identical.

### Two decisions worth knowing

- `line` is checked against the ground and the panel only, not against `surface_raised`. In
  `sage-and-cream-lamplight` the drawn line colour measures 2.89:1 on a field, below 3:1. A field
  therefore sits on the ground colour, so that its border (the line colour) is checked against what it sits on.
- Four colours in the drawn tokens failed 4.5:1 for text on their own hover tint, and were darkened by the smallest
  step that passes. Each is noted in the pack's TOML. They are `need_hover` in `gold-and-rose-lamplight`
  (#856a36 became #7e6533, was 4.18), `linen-and-ink-lamplight` (#7a6b56 became #746652, was 4.23) and
  `sage-and-cream-lamplight` (#647351 became #5f6d4d, was 4.18), and `btn_hover` in `linen-and-ink-day`
  (#80766f became #776e67, was 4.03).

## Golden files

`themes/expected/<id>.css` is the exact compiled text. `themes/expected/<id>.json` lists every check with its
`fg`, `bg`, `role`, `required` and rounded `ratio`, in the order the checks run (the order of the tables above,
surfaces in the order ground, panel, raised). `scripts/gen-expected.mjs` writes both; `src/theme/compile.test.ts`
compares the compiler's output with them for all twelve packs.

## The token layer beside the packs

`themes/base.css` is also a theme file: the only other place where a font family, a pixel radius or a literal
size may be written. It holds what a person chooses separately from colour (typeface pair, size of the words, roomy
or compact rows, movement, stronger contrast, paper grain) as `:root[data-...]` rules on `<html>`, which outrank
the pack's `:root`. The interface's own CSS reads only `--ui-*` properties; `scripts/lint-all.mjs colours` enforces it.
