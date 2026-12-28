import { Link } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import { connection } from "../data/connection.ts";
import { useStore } from "../data/store.ts";
import { go } from "../data/url.ts";
import { clockTime } from "../words/time.ts";

/** What is wrong, and what to do about it, on every page. */
export function Banner({ state }: { state: State | null }) {
  const link = useStore(connection);
  const lost = link.kind === "lost";
  // The page that signs in says it itself.
  const signedOut = state?.claude.checked === true && !state.claude.signed_in && location.pathname !== "/settings/claude";
  if (!lost && !signedOut && (state === null || state.problems.length === 0)) return null;
  return (
    <section className="banner" role="alert" aria-label="Problems">
      {lost && (
        <p>
          <strong>mandalia has not answered since {clockTime(link.since)}.</strong> It is asked again every few seconds. What you see may be out of date.
        </p>
      )}
      {signedOut && (
        <p>
          <strong>Claude is signed out, so nothing can be built.</strong>{" "}
          <Link go={go} href="/settings/claude">
            Sign in again
          </Link>
        </p>
      )}
      {state?.problems.map((p) => (
        <p key={p.fingerprint}>
          <strong>{p.message}</strong> {p.fix}
        </p>
      ))}
    </section>
  );
}
