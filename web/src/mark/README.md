# The peony mark

The owner chose the ink-wash peony (drawing A1) for the mark. This folder draws it from data that
`scripts/gen-mark.mjs` generates out of the chosen drawings (`src/mark/source/*.svg`), so the drawing can be
regenerated and is not hand-copied into code.

    <PeonyMark size={44} />            A1 at 32 px and up, the fallback below 32 px
    <PeonyMark size={16} variant="a1" />   force a drawing

The colours are `--ui-mark-wash-light`, `--ui-mark-wash-deep`, `--ui-mark-leaf` and `--ui-mark-gold` of the
colour pack, so the mark follows the colour set and day or lamplight. Nothing in the mark is a literal colour.

## Decision: what to draw at small sizes (A2 or A4)

The task named two fallbacks for sizes where the ink wash blurs. I rendered A1, A2 and A4 at 16, 24, 32 and
44 px, on the ground and on the panel, in day and lamplight (`mark-test.html`, built as a second page and
served by `sh build/web.sh serve`, then `/mark-test.html?light=lamplight&set=gold-and-rose`). What I saw:

- **A1**, ink wash: at 16 px the soft, displaced edges turn into one pink smudge with a leaf. It is still a
  flower at 24 px and clear at 32 px.
- **A2**, block print: it stays crisp, but at 16 and 24 px it is one dark round blob with a pattern, like a
  coin or a button. It loses the leaf, the gold centre and the two pinks, so it no longer looks like the mark
  in the top bar.
- **A4**, cut paper: at 16 px it is a small pale-pink flower with a gold centre and a green leaf. The shapes
  are hard-edged, so they survive scaling, and it keeps the colours, so it reads as the same mark.

**Chosen: A4 below 32 px** (`SMALL_BELOW_PX = 32`, `SMALL_VARIANT = 'a4'` in `PeonyMark.tsx`). A2 stays in the
data and can be forced with `variant="a2"` (for a one-colour use such as a print), but nothing in the
interface uses it.

This was judged by eye in one browser engine at 1x. It has not been checked at 2x or 3x pixel density, in
WebKit, or by anyone but me. If the owner prefers A2, change `SMALL_VARIANT`; the test in `mark.test.tsx` reads
the constant.
