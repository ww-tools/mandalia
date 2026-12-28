import { useEffect, useRef } from "react";
import { Button, Working } from "../../../vendor/petal/ui";
import type { Updating } from "../api/shapes.ts";
import { send } from "../data/cache.ts";

/** How installing a new version goes, on every page. */
export function UpdateLine({ now }: { now: Updating | null }) {
  const installed = useRef(false);
  const state = now?.state;
  useEffect(() => {
    if (state === "installing") installed.current = true;
    // mandalia was made anew meanwhile, and the files of this page with it.
    else if (installed.current) window.location.reload();
  }, [state]);
  if (now === null) return null;
  const putAway = <Button onPress={() => send("DELETE", "/update", undefined, ["state"])}>Close</Button>;
  return (
    <section className="publish-line" aria-label="Updating" aria-live="polite">
      {now.state === "downloading" && <Working what={`Downloading version ${now.version}`} since={Date.parse(now.since)} />}
      {now.state === "backing_up" && <Working what="Making a backup first" since={Date.parse(now.since)} />}
      {now.state === "installing" && (
        <>
          <Working what={`Installing version ${now.version}`} since={Date.parse(now.since)} />
          <p className="whole">
            mandalia is away for about a minute. This page comes back by itself.
            {now.backup !== null && (
              <>
                {" "}
                A backup was made first. Should mandalia not come back, your data is in <code>{now.backup}</code>.
              </>
            )}
          </p>
        </>
      )}
      {now.state === "done" && (
        <>
          <p>
            <strong>You now have version {now.version}.</strong>
          </p>
          {putAway}
        </>
      )}
      {now.state === "failed" && (
        <>
          <p>
            <strong>Version {now.version} was not installed.</strong> {now.message}
          </p>
          {putAway}
        </>
      )}
    </section>
  );
}
