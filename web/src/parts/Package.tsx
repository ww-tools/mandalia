import { useState } from "react";
import { Button, Dialog } from "../../../vendor/petal/ui";
import type { Package as Shown } from "../api/types/Package.ts";

/** A library given out as a package: where it is published, its newest version, and the switch. */
export function Package({ pack, ready, onPublish }: { pack: Shown; ready: boolean; onPublish: (on: boolean) => unknown }) {
  const { publish, url, newest, published, note } = pack;
  const [asking, setAsking] = useState(false);
  return (
    <>
      <h3>Publishing</h3>
      {url !== null ? (
        <p className="address">
          Published at{" "}
          <a href={url} target="_blank" rel="noreferrer">
            {url.replace(/^https:\/\//, "")}
          </a>
        </p>
      ) : (
        <p>{publish ? "Nothing is published yet." : "It is not published. Other products build in copies of it."}</p>
      )}
      <p className="figures">
        {newest === null ? "It has no version yet." : `Newest version: ${newest}.`}
        {published !== null && published !== newest && ` Newest published: ${published}.`}
      </p>
      {publish && note !== null && <p className="stuck">{note}</p>}
      {publish ? (
        <>
          {!ready && <p className="stuck">Nothing is sent until GitHub is connected and a copy is kept there (under On GitHub).</p>}
          <p>Every new version is put there by itself.</p>
          <div>
            <Button onPress={() => onPublish(false)}>Stop publishing</Button>
          </div>
          <p className="soft small">
            Stopping sends no new versions. What is public stays public, and the copy on GitHub goes on until you choose “Only on this computer”. To hide it
            all, make the repository private on GitHub.
          </p>
        </>
      ) : (
        <>
          {url !== null && <p className="soft small">No new versions are sent. What is there stays public.</p>}
          {ready ? (
            <>
              <p>
                Publishing makes its repository on GitHub public, with its whole history, and puts every new version there by itself. Anyone can read it.
                mandalia first searches it for keys and personal data.
              </p>
              <div>
                <Button onPress={() => setAsking(true)}>Publish it for everyone</Button>
              </div>
            </>
          ) : (
            <p className="soft">To publish it, connect GitHub and keep a copy there first (under On GitHub).</p>
          )}
        </>
      )}
      {/* The yes to making it public. Outside the branches above, so that it can leave after the answer changed them. */}
      <Dialog title="Publish it for everyone?" open={asking} onClose={() => setAsking(false)}>
        <p>Its repository on GitHub becomes public, with its whole history. Anyone can read and copy it.</p>
        <p>From then on, every new version is put there by itself.</p>
        <p>mandalia first searches it for keys and personal data. If it finds any, nothing becomes public and you are told.</p>
        <div className="across">
          <Button
            kind="main"
            onPress={() => {
              setAsking(false);
              return onPublish(true);
            }}>
            Publish it
          </Button>
          <Button kind="bare" onPress={() => setAsking(false)}>
            Cancel
          </Button>
        </div>
      </Dialog>
    </>
  );
}
