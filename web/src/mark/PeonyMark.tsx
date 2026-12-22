// The peony, A1 ink wash (the owner's choice), drawn from data generated out of the chosen drawings.
// Small sizes use the fallback decided in README.md. The colours are --ui-mark-* properties.
import { useId } from 'react';
import { useWords } from '../words/index.ts';
import { PEONY } from './peony-data.ts';
import type { MarkDrawing, MarkShape } from './peony-data.ts';
import './mark.css';

export type MarkVariant = 'a1' | 'a2' | 'a4';

/** Below this many pixels the ink wash loses its petals and the fallback is drawn instead. See README.md. */
export const SMALL_BELOW_PX = 32;
/** The fallback chosen for small sizes. */
export const SMALL_VARIANT: MarkVariant = 'a4';

function shapeEl(sh: MarkShape, key: number, wash: boolean): React.JSX.Element {
  const classes: string[] = [];
  if (sh.role !== null) classes.push(`mk-${sh.role}`);
  if (wash && sh.role !== null && sh.role !== 'leaf') classes.push('mk-wash');
  if (sh.s !== undefined) classes.push(`mk-stroke-${sh.s === 'cutout' ? 'cut' : sh.s}`);
  const className = classes.length === 0 ? undefined : classes.join(' ');
  const strokeProps =
    sh.s === undefined ? {} : { strokeWidth: sh.sw, strokeLinecap: sh.cap === 1 ? ('round' as const) : undefined, strokeLinejoin: 'round' as const };
  if (sh.t === 'c') return <circle key={key} cx={sh.cx} cy={sh.cy} r={sh.r} className={className} fillOpacity={sh.o} />;
  return <path key={key} d={sh.d} transform={sh.tr} className={className} fill={sh.role === null ? 'none' : undefined} fillOpacity={sh.o} {...strokeProps} />;
}

function Drawn({ drawing, filterId, wash }: { drawing: MarkDrawing; filterId: string; wash: boolean }): React.JSX.Element {
  const f = drawing.filter;
  const freq = f === null ? '0.03' : (/baseFrequency="([^"]*)"/.exec(f.turbulence)?.[1] ?? '0.03');
  const seed = f === null ? '7' : (/seed="([^"]*)"/.exec(f.turbulence)?.[1] ?? '7');
  return (
    <>
      {f !== null && (
        <defs>
          <filter id={filterId} x="-10%" y="-10%" width="120%" height="120%">
            <feTurbulence type="fractalNoise" baseFrequency={freq} numOctaves={2} seed={seed} result="n" />
            <feDisplacementMap in="SourceGraphic" in2="n" scale={f.scale} xChannelSelector="R" yChannelSelector="G" />
          </filter>
        </defs>
      )}
      {[1, 2].map((g) => (
        <g key={g} filter={f === null ? undefined : `url(#${filterId})`}>
          {drawing.shapes.map((sh, i) => (sh.g === g ? shapeEl(sh, i, wash) : null))}
        </g>
      ))}
      {drawing.shapes.map((sh, i) => (sh.g === 0 ? shapeEl(sh, i, wash) : null))}
    </>
  );
}

export interface PeonyMarkProps {
  /** Width and height in pixels. */
  size?: number;
  /** Force a drawing; by default A1, and the small fallback below SMALL_BELOW_PX. */
  variant?: MarkVariant;
}

export function PeonyMark({ size = 44, variant }: PeonyMarkProps): React.JSX.Element {
  const { t } = useWords();
  const raw = useId().replace(/[^a-zA-Z0-9_-]/g, '');
  const chosen: MarkVariant = variant ?? (size < SMALL_BELOW_PX ? SMALL_VARIANT : 'a1');
  return (
    <svg role="img" aria-label={t('app.mark_label')} width={size} height={size} viewBox="0 0 200 200" className={`mark mk-${chosen}`} focusable="false">
      <Drawn drawing={PEONY[chosen]} filterId={`mk${raw}`} wash={chosen === 'a1'} />
    </svg>
  );
}
