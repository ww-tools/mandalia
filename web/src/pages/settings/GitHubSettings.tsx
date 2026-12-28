import { Fragment, useState } from "react";
import type { GitHub } from "../../api/shapes.ts";
import { attempt, put, send, useQuery } from "../../data/cache.ts";
import { say } from "../../data/notice.ts";
import { Button } from "../../ui/Button.tsx";
import { Radios } from "../../ui/Radios.tsx";
import { Section } from "../../ui/Section.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { Working } from "../../ui/Working.tsx";

/** The one address in the engine's messages that the person may want to open. */
const APPS = "https://github.com/settings/applications";

const REPOSITORY = "A repository is a place on GitHub that holds one product’s files and their history.";

const connect = (): Promise<unknown> => send("POST", "/github/connect", undefined, ["state"]);
const disconnect = (): Promise<unknown> => send("DELETE", "/github", undefined, ["state"]);
const choose = (place: string): Promise<unknown> => send("POST", "/github/place", { place }, ["state"]);

function Message({ text, className }: { text: string; className?: string }) {
  return (
    <p className={className}>
      {text.split(APPS).map((part, i) => (
        <Fragment key={String(i)}>
          {i > 0 && (
            <a href={APPS} target="_blank" rel="noreferrer">
              {APPS}
            </a>
          )}
          {part}
        </Fragment>
      ))}
    </p>
  );
}

/** How long it has been is counted from when this page first showed it. */
function Running({ step }: { step: string }) {
  const [since] = useState(() => new Date().toISOString());
  return <Working step={step} since={since} />;
}

function Code({ link, code }: { link: string | null; code: string | null }) {
  const copy = async (): Promise<void> => {
    try {
      await navigator.clipboard.writeText(code ?? "");
      say("The code is copied.");
    } catch {
      say("The code could not be copied. Select it and copy it yourself.");
    }
  };
  return (
    <>
      <p>Open GitHub’s page and enter this code there. On that page mandalia is called “GitHub CLI”.</p>
      {code !== null && (
        <div className="across">
          <strong className="github-code">{code}</strong>
          <Button onPress={copy}>Copy the code</Button>
        </div>
      )}
      <div className="across">
        {link !== null && (
          <a className="button main" href={link} target="_blank" rel="noreferrer">
            Open GitHub
          </a>
        )}
        <Button kind="bare" onPress={disconnect}>
          Cancel
        </Button>
      </div>
      <Running step="Waiting for you at GitHub" />
      <p className="soft">The code works for 15 minutes.</p>
    </>
  );
}

/** The places are named by their number, so that they stay in the engine's order whatever they are called. */
function Places({ places, value, onChoose }: { places: string[]; value: string; onChoose: (place: string) => void }) {
  const words = Object.fromEntries(places.map((place, i) => [String(i), i === 0 ? `${place}, your own account (recommended)` : place]));
  return <Radios name="Where new repositories go" words={words} value={String(places.indexOf(value))} onChoose={(i) => onChoose(places[Number(i)] ?? value)} />;
}

function ChoosePlace({ github }: { github: GitHub }) {
  const [picked, setPicked] = useState<string | null>(null);
  const place = picked ?? github.place ?? github.places[0] ?? "";
  return (
    <Section name="One question">
      <p>You are signed in as {github.account}. Where should new repositories go?</p>
      <p className="soft">{REPOSITORY}</p>
      <Places places={github.places} value={place} onChoose={setPicked} />
      <p>
        <Button kind="main" onPress={() => choose(place)}>
          Put them there
        </Button>
      </p>
    </Section>
  );
}

function Connected({ github }: { github: GitHub }) {
  const change = (place: string): void => {
    put<GitHub>("/github", (g) => ({ ...g, place }));
    void attempt(choose(place));
  };
  return (
    <>
      <Section name="Account">
        <p className="good">Connected to GitHub as {github.account}.</p>
        {github.message !== null && <Message text={github.message} className="stuck" />}
        <p className="soft">{REPOSITORY}</p>
        <p>
          <Button onPress={disconnect}>Disconnect</Button>
        </p>
      </Section>
      {github.places.length > 1 && (
        <Section name="New repositories">
          <Places places={github.places} value={github.place ?? github.places[0] ?? ""} onChoose={change} />
          <p className="soft">A change here counts for new repositories only.</p>
        </Section>
      )}
    </>
  );
}

function Shown({ github }: { github: GitHub }) {
  switch (github.state) {
    case "idle":
      return (
        <Section name="Your account">
          {github.message !== null && <Message text={github.message} />}
          <p>Every product gets its own private repository on GitHub, kept up to date by itself; nothing is public.</p>
          <p>{REPOSITORY}</p>
          <p>GitHub will ask for access to all your repositories; mandalia only touches the ones it made itself.</p>
          <p>
            <Button kind="main" onPress={connect}>
              Connect GitHub
            </Button>
          </p>
        </Section>
      );
    case "starting":
      return (
        <Section name="Sign-in">
          <Running step="Asking GitHub for a code" />
        </Section>
      );
    case "waiting":
      return (
        <Section name="Sign-in">
          <Code link={github.link} code={github.code} />
        </Section>
      );
    case "choose_place":
      return <ChoosePlace github={github} />;
    case "connected":
      return <Connected github={github} />;
    case "failed":
      return (
        <Section name="Sign-in">
          <Message text={github.message ?? "The sign-in did not work."} className="stuck" />
          <p>
            <Button kind="main" onPress={connect}>
              Connect again
            </Button>
          </p>
        </Section>
      );
  }
}

export function GitHubSettings() {
  return (
    <When of={useQuery<GitHub>("/github")} meanwhile={<Skeleton rows={3} />}>
      {(github) => <Shown github={github} />}
    </When>
  );
}
