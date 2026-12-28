import { Button } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import type { Usage } from "../api/types/Usage.ts";
import { send } from "../data/cache.ts";
import { until } from "../words/time.ts";
import { usageName } from "../words/words.ts";

function Meter({ usage, reserve }: { usage: Usage; reserve: number }) {
  const percent = Math.round(usage.used * 100);
  const resets = usage.resets_at === null ? "" : `. Starts again ${until(usage.resets_at)}`;
  const shares = `${100 - reserve}% is for mandalia, ${reserve}% is kept for you${resets}`;
  return (
    <span className="meter" data-tip={shares}>
      <span className="unseen">{shares}</span>
      <span className="figures">
        {percent}% of {usageName(usage.name)}
      </span>
      <span className="meter-line" aria-hidden="true">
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
    <footer className="status-line small">
      {/* Petal's BackToTop moves aside from what has a tip: so it stays above this whole line, not only its buttons. */}
      <span className="keep-clear" data-tip="" aria-hidden="true" />
      {words !== null && <p className="stuck">{words}</p>}
      <Button kind="bare" onPress={() => send("POST", paused ? "/resume" : "/pause", undefined, ["state"])}>
        {paused ? "Go on with the work" : "Pause all work"}
      </Button>
      {state.usage.length > 0 && (
        <div className="usage">
          <span className="soft">Claude use</span>
          {state.usage.map((u) => (
            <Meter key={u.name} usage={u} reserve={state.settings.reserve_percent} />
          ))}
        </div>
      )}
    </footer>
  );
}
