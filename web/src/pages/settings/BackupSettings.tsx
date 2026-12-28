import { useState } from "react";
import { call } from "../../api/client.ts";
import type { Backup, State, Update } from "../../api/shapes.ts";
import { attempt, dataOf, refreshAll, send, useQuery } from "../../data/cache.ts";
import { say } from "../../data/notice.ts";
import { Button } from "../../ui/Button.tsx";
import { Section } from "../../ui/Section.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { clockTime, day } from "../../words/time.ts";
import { fileSize } from "../ticket/Files.tsx";

/** Version numbers are compared as numbers: 0.10.0 is newer than 0.9.0. */
const newer = (a: string, b: string): boolean => a.localeCompare(b, "en", { numeric: true }) > 0;

function UpdateNews({ update: u, look }: { update: Update; look: () => Promise<void> }) {
  const running = dataOf(useQuery<State>("/state"))?.updating?.state;
  if (u.trouble !== null)
    return (
      <>
        <p>{u.trouble}</p>
        <p>
          <Button onPress={look}>Look again</Button>
        </p>
      </>
    );
  if (u.latest === null) return <p>You have version {u.current}. There is no word of a newer one.</p>;
  if (!newer(u.latest, u.current)) return <p className="good">Version {u.current} is the newest.</p>;
  const busy = running === "downloading" || running === "backing_up" || running === "installing";
  return (
    <>
      <p>
        <strong>Version {u.latest} is out.</strong> You have {u.current}.
      </p>
      <p className="as-written">{u.notes}</p>
      {busy ? (
        <p>It is being installed now.</p>
      ) : (
        <>
          <p className="soft">A backup is made first. mandalia is then away for about a minute. Work that is running goes on.</p>
          <p>
            <Button kind="main" onPress={() => send("POST", "/update", undefined, ["state"])}>
              Install it
            </Button>
          </p>
        </>
      )}
    </>
  );
}

export function BackupSettings() {
  const backups = useQuery<Backup[]>("/backups");
  const [update, setUpdate] = useState<Update | null>(null);
  const look = async (): Promise<void> => setUpdate(await attempt(call<Update>("GET", "/update")));
  // Installing a newer version, when one is offered, comes before another backup.
  const offered = update !== null && update.trouble === null && update.latest !== null && newer(update.latest, update.current);
  const back = async (): Promise<void> => {
    const made = await send<{ file: string }>("POST", "/backup", undefined, []);
    refreshAll();
    say(`Saved as ${made.file}.`);
  };
  return (
    <>
      <Section name="Updates">
        {update === null ? (
          <p>
            <Button onPress={look}>Look for a newer version</Button>
          </p>
        ) : (
          <UpdateNews update={update} look={look} />
        )}
      </Section>
      <Section name="Backups">
        <p>
          <Button kind={offered ? "second" : "main"} onPress={back}>
            Make a backup now
          </Button>
        </p>
        <When of={backups} meanwhile={<Skeleton rows={4} />}>
          {(list) => (
            <ul className="ruled">
              {list.map((b) => (
                <li key={b.file} className="linked">
                  <span>
                    {day(b.at)}, {clockTime(b.at)}
                  </span>
                  <code className="soft backup-file">{b.file}</code>
                  <span className="soft figures">{fileSize(b.size)}</span>
                </li>
              ))}
            </ul>
          )}
        </When>
      </Section>
    </>
  );
}
