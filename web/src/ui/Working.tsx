import { duration, stopwatch, useNow } from "../words/time.ts";
import "./ui.css";

interface Props {
  step: string;
  since: string;
  /** Minutes this usually takes, when there is enough to go by. */
  usual?: number | null;
  detail?: string | null;
}

/** Something is running: which step, for how long, how long it usually takes, and movement. */
export function Working({ step, since, usual = null, detail = null }: Props) {
  const ms = useNow() - new Date(since).getTime();
  const share = usual === null ? null : Math.min(ms / (usual * 60_000), 0.96);
  return (
    <div className="working">
      <p className="small working-words">
        <span>{step}</span>
        <span className="figures">
          <span>{stopwatch(ms)}</span>
          {usual !== null && <span className="soft">of about {duration(usual * 60_000)}</span>}
        </span>
      </p>
      <div className={share === null ? "track open-ended" : "track"} aria-hidden="true">
        <span style={share === null ? undefined : { width: `${Math.max(share * 100, 4)}%` }} />
      </div>
      {detail !== null && detail !== "" && <p className="small soft">{detail}</p>}
    </div>
  );
}
