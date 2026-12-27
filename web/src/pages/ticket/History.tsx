import type { Event } from "../../api/types/Event.ts";
import { sentence } from "../../words/events.ts";
import { ago, useMinute } from "../../words/time.ts";

export function History({ events }: { events: readonly Event[] }) {
  const now = useMinute();
  return (
    <section>
      <div className="head">
        <h2>What happened</h2>
      </div>
      <ol className="history small">
        {events.map((e) => (
          <li key={e.id}>
            <span className="soft figures">{ago(e.at, now)}</span>
            <span>{sentence(e)}</span>
          </li>
        ))}
      </ol>
    </section>
  );
}
