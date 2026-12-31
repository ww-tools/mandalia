import { Button } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import type { Usage } from "../api/types/Usage.ts";
import { send } from "../data/cache.ts";
import { HoursWait } from "../parts/HoursWait.tsx";
import { until } from "../words/time.ts";
import { usageName } from "../words/words.ts";

/** Not Petal's Meter: this one marks where the part kept for the person begins. */
function UsageGauge({ usage, reserve }: { usage: Usage; reserve: number }) {
  const percent = Math.round(usage.used * 100);
  const resets = usage.resets_at === null ? "" : `. Starts again ${until(usage.resets_at)}`;
  const shares = `${100 - reserve}% is for mandalia, ${reserve}% is kept for you${resets}`;
  return (
    <span className="gauge" data-tip={shares}>
      <span className="unseen">{shares}</span>
      <span className="figures">
        {percent}% of {usageName(usage.name)}
      </span>
      <span className="gauge-line" aria-hidden="true">
        <span style={{ width: `${Math.min(percent, 100)}%` }} />
        <i style={{ left: `${100 - reserve}%` }} />
      </span>
    </span>
  );
}

/** Nothing while work goes on as it should. */
function pauseWords(state: State): string | null {
  if (state.settings.paused) return "All work is paused.";
  if (state.paused_until !== null) return `Work rests until ${until(state.paused_until)}, to keep some Claude use for you.`;
  return null;
}

export function StatusLine({ state }: { state: State }) {
  const paused = state.settings.paused;
  const words = pauseWords(state);
  return (
    // Petal's BackToTop moves aside from what has a tip: the empty one keeps it off this whole line, not only its buttons.
    <footer className="status-line small" data-tip="">
      {words !== null && <p className="stuck">{words}</p>}
      {state.products
        .filter((p) => p.hunting)
        .map((p) => (
          <p key={p.id}>Looking for speed-ups in {p.name}.</p>
        ))}
      <HoursWait state={state} small />
      <Button kind="bare" onPress={() => send("POST", paused ? "/resume" : "/pause", undefined, ["state"])}>
        {paused ? "Go on with the work" : "Pause all work"}
      </Button>
      {state.usage.length > 0 && (
        <div className="usage">
          <span className="soft">Claude use</span>
          {state.usage.map((u) => (
            <UsageGauge key={u.name} usage={u} reserve={state.settings.reserve_percent} />
          ))}
        </div>
      )}
    </footer>
  );
}
