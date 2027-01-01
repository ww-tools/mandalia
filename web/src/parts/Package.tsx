import { Button, Dialog, Radios } from "petal";
import { useState } from "react";
import type { Package as Shown } from "../api/types/Package.ts";
import type { PackageFind } from "../api/types/PackageFind.ts";
import type { Product } from "../api/types/Product.ts";

const WAYS = { whole: "The whole product", package: "Only the package" } as const;

/** What the search found, each with the person's way to say that it is harmless. */
function Finds({ found, onFine }: { found: PackageFind[]; onFine: (ids: string[]) => unknown }) {
  return (
    <>
      <p>
        Look at each one in the product. Say “That is fine” only when it is harmless: it may then become public, and mandalia does not stop at it again.
        Publishing goes on once nothing is left.
      </p>
      <ul className="ruled" aria-label="What was found">
        {found.map(({ kind, file, ids }) => {
          // As a question about the copy on GitHub says it: "token" is no beginner's word.
          const what = `${kind.replace("token", "key")} in ${file ?? "the notes on its changes"}`;
          return (
            <li key={ids[0]} className="find">
              <span>
                {what.charAt(0).toUpperCase() + what.slice(1)}
                {ids.length > 1 && <span className="soft figures"> ({ids.length} places)</span>}
              </span>
              <Button label={`That is fine: ${what}`} onPress={() => onFine(ids)}>
                That is fine
              </Button>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** A library given out as a package: where it is published, its newest version, and the switch. */
export function Package({
  pack,
  repository: { github_public: isPublic, github_url },
  ready,
  onPublish,
  onFine,
}: {
  pack: Shown;
  /** The product's own, as GitHub last said. `pack.open` only says that versions were sent there. */
  repository: Pick<Product, "github_public" | "github_url">;
  ready: boolean;
  onPublish: (on: boolean, only?: boolean) => unknown;
  onFine: (ids: string[]) => unknown;
}) {
  const { publish, only, open, url, newest, published, note, found } = pack;
  const [asking, setAsking] = useState(false);
  // What is public already cannot be taken back here, so that is offered first. Else the way that shows less.
  const [way, setWay] = useState<keyof typeof WAYS>("package");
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
        <p>{publish ? "Nothing is published yet." : "It is not published, so other products cannot take it in."}</p>
      )}
      <p className="figures">
        {newest === null ? "It has no version yet." : `Newest version: ${newest}.`}
        {published !== null && published !== newest && ` Newest published: ${published}.`}
      </p>
      {publish && note !== null && <p className="stuck">{note}</p>}
      {publish && found.length > 0 && <Finds found={found} onFine={onFine} />}
      {publish ? (
        <>
          {!ready && <p className="stuck">Nothing is sent until GitHub is connected and a copy is kept there (under On GitHub).</p>}
          <p>
            {only
              ? isPublic
                ? "Only the package is put out. The product's repository is public from before."
                : "Only the package is public. The product's repository stays private."
              : isPublic
                ? `The whole product is public, with its history.${open || published === null ? "" : ` Version ${published} is put there too once the copy on GitHub is up to date.`}`
                : open
                  ? "The product's repository is not public on GitHub at the moment. The next version that is sent there makes it public again."
                  : `The whole product becomes public, with its history, once its copy on GitHub is up to date.${published === null ? "" : ` Version ${published} is then put there too.`}`}{" "}
            Every new version is put there by itself.
          </p>
          <div>
            <Button onPress={() => onPublish(false)}>Stop publishing</Button>
          </div>
          <p className="soft small">
            {only
              ? "Stopping sends no new versions. The package's repository stays as it is. To hide it, make that repository private on GitHub."
              : "Stopping sends no new versions. What is public stays public, and the copy on GitHub goes on until you choose “Only on this computer”. To hide it all, make the repository private on GitHub."}
          </p>
        </>
      ) : (
        <>
          {url !== null && (
            <p className="soft small">No new versions are sent.{(isPublic || !url.startsWith(`${github_url}/`)) && " What is there stays public."}</p>
          )}
          {ready ? (
            <>
              <p>
                Publish the whole product or only the package. Anyone can read what is published, and every new version is put there by itself. mandalia first
                searches it for keys and personal data.
              </p>
              <div>
                <Button
                  onPress={() => {
                    setWay(isPublic ? "whole" : "package");
                    setAsking(true);
                  }}>
                  Publish it for everyone
                </Button>
              </div>
            </>
          ) : (
            <p className="soft">To publish it, connect GitHub and keep a copy there first (under On GitHub).</p>
          )}
        </>
      )}
      {/* The yes to making it public. Outside the branches above, so that it can leave after the answer changed them. */}
      <Dialog title="Publish it for everyone?" open={asking} onClose={() => setAsking(false)}>
        <Radios label="What becomes public?" words={WAYS} value={way} onChoose={setWay} />
        <p>
          <strong>The whole product:</strong> its repository on GitHub {isPublic ? "is public already" : "becomes public"}, with all its code and its whole
          history.
        </p>
        <p>
          <strong>Only the package:</strong> a new public repository, named after the package, holds a short README and the packed file of each version. None of
          the product's code or history goes there.{" "}
          {isPublic ? "The product's repository is public already and stays so." : "The product's repository stays private."}
        </p>
        <p>Anyone can read and copy what is public. From then on, every new version is put there by itself.</p>
        {published !== null && (way === "package") !== only && (
          <p>Version {published} is published already. It stays where it is, and is put in the new place too, right away.</p>
        )}
        <p>
          mandalia first searches {way === "whole" ? "the product and its history" : "the packed file"} for keys and personal data. If it finds any, nothing is
          published and you are told.
        </p>
        <div className="across">
          <Button
            kind="main"
            onPress={() => {
              setAsking(false);
              return onPublish(true, way === "package");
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
