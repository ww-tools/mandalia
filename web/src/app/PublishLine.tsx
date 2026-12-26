import type { Publishing } from "../api/shapes.ts";
import { send } from "../data/cache.ts";
import { Button } from "../ui/Button.tsx";
import { Working } from "../ui/Working.tsx";

/** How publishing goes, on every page, since it can need the person for a sign-in. */
export function PublishLine({ now }: { now: Publishing | null }) {
  if (now === null) return null;
  const putAway = <Button onPress={() => send("DELETE", "/publishing", undefined, ["state"])}>Close</Button>;
  return (
    <section className="publish-line" aria-label="Publishing" aria-live="polite">
      {now.state === "preparing" && <Working step={`Getting ready to publish ${now.product}`} since={now.since} />}
      {now.state === "publishing" && <Working step={`Publishing ${now.product}`} since={now.since} />}
      {now.state === "sign_in" && now.link !== null && (
        <>
          <p>
            <strong>Sign in to Cloudflare to publish {now.product}.</strong> Enter the code <strong className="publish-code">{now.code}</strong> on its page. It
            works for five minutes.
          </p>
          <a className="button main" href={now.link} target="_blank" rel="noreferrer">
            Open Cloudflare
          </a>
        </>
      )}
      {now.state === "done" && now.message !== null && (
        <>
          <p>
            <strong>{now.product} is published.</strong>{" "}
            <a href={now.message} target="_blank" rel="noreferrer">
              {now.message}
            </a>
            {now.message.startsWith("https://claude.ai/") && ". Only you can open it until you share it in Claude."}
          </p>
          {putAway}
        </>
      )}
      {now.state === "failed" && (
        <>
          <p>
            <strong>{now.product} was not published.</strong> {now.message}
          </p>
          {putAway}
        </>
      )}
    </section>
  );
}
