import type { ProductCard } from "../api/types/ProductCard.ts";
import { send } from "../data/cache.ts";
import { say } from "../data/notice.ts";
import { runSentence, whoUses } from "../words/words.ts";
import { Button } from "./Button.tsx";

export function addressOf(slug: string): string {
  return `http://${slug}.localhost:${location.port}`;
}

/** Whether it runs, and where. */
export function RunLine({ product: p }: { product: ProductCard }) {
  if (p.run_state === "running")
    return (
      <p>
        <span className="good">Running</span>{" "}
        <a href={addressOf(p.slug)} target="_blank" rel="noreferrer" className="soft">
          {addressOf(p.slug).slice("http://".length)}
        </a>
      </p>
    );
  return <p className={p.run_state === "broken" || p.plan_state === "failed" ? "stuck" : "soft"}>{runSentence(p)}</p>;
}

/** Open, Stop and Start, whichever fit how it stands. */
export function RunButtons({ product: p }: { product: ProductCard }) {
  const start = () => send("POST", `/products/${p.key}/start`, undefined, ["state"]);
  const stop = async (): Promise<void> => {
    const { used_by } = await send<{ used_by: string[] }>("POST", `/products/${p.key}/stop`, undefined, ["state"]);
    if (used_by.length > 0) say(`${whoUses(used_by, p.name)} and cannot reach it until ${p.name} is started again.`);
  };
  return (
    <>
      {p.run_state === "running" && (
        <a className="button" href={addressOf(p.slug)} target="_blank" rel="noreferrer">
          Open
        </a>
      )}
      {p.run_state === "running" && <Button onPress={stop}>Stop</Button>}
      {(p.run_state === "stopped" || p.run_state === "broken") && <Button onPress={start}>Start</Button>}
    </>
  );
}
