// A test page for the mark at its small sizes: A1, A2 and A4 at 16, 24, 32 and 44 px, on the ground and on the
// panel, for every colour set. Open mark-test.html (`sh build/web.sh serve`, then /mark-test.html?light=lamplight).
// Not part of the application. The decision it supports is recorded in README.md in this folder.
import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import '../fonts/index.ts';
import '../../themes/base.css';
import '../styles/global.css';
import { COLOUR_SETS } from '../theme/packs.ts';
import { applyLook, DEFAULT_LOOK } from '../theme/apply.ts';
import type { Look } from '../theme/apply.ts';
import { PeonyMark } from './PeonyMark.tsx';
import type { MarkVariant } from './PeonyMark.tsx';

const SIZES = [16, 24, 32, 44] as const;
const VARIANTS: readonly MarkVariant[] = ['a1', 'a2', 'a4'];

const params = new URLSearchParams(window.location.search);
const light: Look['light'] = params.get('light') === 'lamplight' ? 'lamplight' : 'day';
const set = params.get('set') ?? DEFAULT_LOOK.colours;
applyLook(document, { ...DEFAULT_LOOK, light, colours: set, paper_grain: false }, false);

function Row({ variant }: { variant: MarkVariant }): React.JSX.Element {
  return (
    <tr>
      <th scope="row">{variant.toUpperCase()}</th>
      {SIZES.map((s) => (
        <td key={s} data-size={s}>
          <span style={{ display: 'inline-flex', gap: '1rem', alignItems: 'center' }}>
            <PeonyMark size={s} variant={variant} />
            <span style={{ background: 'var(--ui-surface-panel)', padding: '0.25rem', display: 'inline-flex' }}>
              <PeonyMark size={s} variant={variant} />
            </span>
          </span>
        </td>
      ))}
    </tr>
  );
}

function Page(): React.JSX.Element {
  return (
    <main style={{ padding: '1.5rem' }}>
      <h1>Mark at small sizes ({light}, {set})</h1>
      <p>Columns are 16, 24, 32 and 44 pixels. Each cell shows the mark on the ground and on the panel.</p>
      <table>
        <thead>
          <tr>
            <th scope="col">Drawing</th>
            {SIZES.map((s) => (
              <th key={s} scope="col">
                {s} px
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {VARIANTS.map((v) => (
            <Row key={v} variant={v} />
          ))}
        </tbody>
      </table>
      <p>Sets: {COLOUR_SETS.join(', ')} (add ?set=gold-and-rose, ?light=lamplight).</p>
    </main>
  );
}

const el = document.getElementById('root');
if (el !== null) createRoot(el).render(<StrictMode><Page /></StrictMode>);
