# Timeline

**What is there.** `web/src/pages/timeline/`: `model.ts` is all the reckoning, without the page (where a bar lies, which zoom, which rows, which chain); `view.ts` the zoom and the place in time; `ProductRows.tsx` the rows; `Chart.tsx` what is drawn in them; `Waits.tsx` the lines; `ends.ts` saves a moved milestone end. An open ticket's bar is reckoned in the browser: its size at the usual pace of its product's finished tickets, after what it waits for, not before the day it is due (MAND-70). Dates and a milestone's length are reckoned from all tickets of the product, and the filters only then say what is drawn. `waits_for` names unfinished tickets only, so lines never lead to finished ones.

**How to get there.** "Timeline" in the top bar, or from an open milestone ("Only these tickets on").

**Using it.** Zoom Hours, Days, Weeks (kept in this browser as `timeline.zoom`; unchosen, it fits what is going on). Over the drawing the wheel and a drag move through time; over the names the wheel scrolls the page. With the focus in the drawing, the left and right arrows move and Home goes back, as "Today" does. A milestone's name opens and folds it; finished ones start folded. A milestone under way shows its finished tickets as one row, and only as many open ones as let all rows fit the window (measured in `room.ts`, until something is opened or closed by hand), one or two of them still to come and one being built where there is room for it ("n more to come", or "n more open" when one being built, late or needing the person is among those left out). On a phone the names stand over their drawings, a milestone's progress words beside its name. With several products each is one row until "Open". The handle at a milestone's end is dragged to another day, or moved a day by the arrow keys; "Undo" goes back to the day before the first move, however fast the moves were. Pointing at a ticket, or choosing it, shows its lines, and the other rows step back.

**Try it.** `cd web && npm run build && node tests/mock/server.ts`, `/timeline?product=PDF`. `tests/browser/timeline.spec.ts`, `tests/unit/timeline.test.ts`.

**What easily goes wrong.**
- The drawing is placed in pixels from the width of the axis, so every `.tl-track` has to be as wide and start at the same place as that one. A row with a narrower drawing shows wrong dates.
- The tracks are `overflow: clip`, not `hidden`: a hidden one is scrolled by the browser to show what has the focus, and leaves its dates.
- What is outside the window in time is not drawn. A test that wants a version or a milestone's end far off chooses Weeks first.
- What is above the rows and how high they are decides how many tickets show on a phone: look at 390 by 844 with long names and several milestones after changing either.
- On a phone Petal's rules hold: a button 44 px and a name's link 36 px high, no words cut off. The drawing starts in the empty lower part of what is above it (negative `margin-top`).
- The zoom's words must stay whole in every typeface and size. Petal's `.radio` breaks inside words (`overflow-wrap: anywhere`), so it counts as almost no width and a line that may not wrap squeezes it to "Hour/s". Never `nowrap` on `.tl-tools`: the words are kept whole and "Today" goes to a second line where the letters are wide. Looking at the usual typeface alone does not show it.
- On a phone a drawing has no height from its name: each kind of row with a drawing needs a `min-height`, or its bars are clipped away.
- One save of a milestone's day is on its way at a time, then the latest asked for (`ends.ts`); meanwhile the page shows that one, not the answer's.
- A changed date that was taken back counts as set by the person, also when mandalia had set it before.
- No tickets (a filter or search finds none): "No tickets to show." A refused date change shows the engine's message and no Undo.
- Reload keeps the zoom only; folds and the place in time start over.
