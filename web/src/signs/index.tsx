// The hand-drawn signs of the chosen design (signs.svg.md). Always paired with words; never colour alone.
// Colours come from --ui- properties: the petal is the needs-you words colour, the ring is the cool "Stuck" blue.
import type { CSSProperties } from 'react';

const base: CSSProperties = { flex: 'none' };

export function NeedsYouSign(): React.JSX.Element {
  return (
    <svg aria-hidden="true" focusable="false" className="sign sign--needs" width="13" height="15" viewBox="0 0 13 15" style={base}>
      <path
        d="M6.5,14 C1.5,10.5 0.5,5.5 4,1.8 Q5.3,0.6 6.5,2.2 Q7.7,0.6 9,1.8 C12.5,5.5 11.5,10.5 6.5,14Z"
        fill="var(--ui-status-warn)"
      />
    </svg>
  );
}

export function StuckSign(): React.JSX.Element {
  return (
    <svg aria-hidden="true" focusable="false" className="sign sign--stuck" width="13" height="15" viewBox="0 0 13 15" style={base}>
      <circle cx="6.5" cy="8" r="4.6" fill="none" stroke="var(--ui-status-info)" strokeWidth="2" />
    </svg>
  );
}

export function TickSign(): React.JSX.Element {
  return (
    <svg aria-hidden="true" focusable="false" className="sign sign--tick" width="18" height="18" viewBox="0 0 18 18" style={base}>
      <path
        d="M3,9.5 C5,11 6.5,12.5 7.6,14.5 C10,9.5 12.5,6 15.5,3.2"
        fill="none"
        stroke="var(--ui-status-ok)"
        strokeWidth="2.1"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

export function DashedSign(): React.JSX.Element {
  return (
    <svg aria-hidden="true" focusable="false" className="sign sign--dashed" width="18" height="18" viewBox="0 0 18 18" style={base}>
      <circle cx="9" cy="9.5" r="5" fill="none" stroke="var(--ui-line)" strokeWidth="1.8" strokeDasharray="2.6 2.4" />
    </svg>
  );
}

/** The notebook margin line of the Activity page and the setup notes. Place inside a `position: relative` box. */
export function MarginLine({ left }: { left: string }): React.JSX.Element {
  return <div aria-hidden="true" className="margin-line" style={{ left }} />;
}

export type StateSignKind = 'needs_you' | 'stuck' | 'ok' | 'later';

export function StateSign({ kind }: { kind: StateSignKind }): React.JSX.Element {
  switch (kind) {
    case 'needs_you':
      return <NeedsYouSign />;
    case 'stuck':
      return <StuckSign />;
    case 'ok':
      return <TickSign />;
    case 'later':
      return <DashedSign />;
  }
}
