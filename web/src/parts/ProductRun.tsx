import { Button, Link, toast } from "../../../vendor/petal/ui";
import type { ProductCard } from "../api/types/ProductCard.ts";
import { send } from "../data/cache.ts";
import { go } from "../data/url.ts";
import { runSentence, whoUses } from "../words/words.ts";

export function addressOf(slug: string): string {
  return `http://${slug}.localhost:${location.port}`;
}

/** Whether it runs, and where. mandalia's own product is the app on the screen, not one beside it. */
export function RunLine({ product: p }: { product: ProductCard }) {
  if (p.itself) return <p>This is the app you are using</p>;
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
    if (used_by.length > 0) toast(`${whoUses(used_by, p.name)} and cannot reach it until ${p.name} is started again.`);
  };
  if (p.itself)
    return (
      <Link go={go} href="/" className="button">
        Open
      </Link>
    );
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
