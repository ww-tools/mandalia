import { useState } from "react";
import { call } from "../../api/client.ts";
import type { Backup, Update } from "../../api/shapes.ts";
import { attempt, refreshAll, send, useQuery } from "../../data/cache.ts";
import { say } from "../../data/notice.ts";
import { Button } from "../../ui/Button.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { clockTime, day } from "../../words/time.ts";
import { fileSize } from "../ticket/Files.tsx";
import { Section } from "./Section.tsx";

function UpdateNews({ update: u }: { update: Update }) {
  if (u.latest === null) return <p>You have version {u.current}. There is no word of a newer one.</p>;
  if (u.current === u.latest) return <p className="good">Version {u.current} is the newest.</p>;
  return (
    <div className="stack">
      <p>
        <strong>Version {u.latest} is out.</strong> You have {u.current}. To get it, run <code>mandalia update</code>.
      </p>
      <p className="as-written">{u.notes}</p>
    </div>
  );
}

export function BackupSettings() {
  const backups = useQuery<Backup[]>("/backups");
  const [update, setUpdate] = useState<Update | null>(null);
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
            <Button onPress={async () => setUpdate(await attempt(call<Update>("GET", "/update")))}>Look for a newer version</Button>
          </p>
        ) : (
          <UpdateNews update={update} />
        )}
      </Section>
      <Section name="Backups">
        <p>
          <Button onPress={back}>Make a backup now</Button>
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
