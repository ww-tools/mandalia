import { useEffect, useState } from "react";
import { Button, Field, Working } from "../../../../vendor/petal/ui";
import { call } from "../../api/client.ts";
import type { SignIn } from "../../api/shapes.ts";
import { refresh, send, sends } from "../../data/cache.ts";

const LOOK_EVERY_MS = 1200;

type Progress = { kind: "resting" } | { kind: "running"; since: string; now: SignIn };

function goesOn(s: SignIn): boolean {
  return s.state === "starting" || s.state === "waiting_for_code" || s.state === "checking";
}

function CodeForm({ link }: { link: string | null }) {
  const [code, setCode] = useState("");
  const submit = async (): Promise<void> => {
    if (code.trim() !== "") await send("POST", "/claude/sign-in/code", { code: code.trim() }, []);
  };
  return (
    <form className="stack" onSubmit={sends(submit)}>
      {link !== null && (
        <p>
          <a className="button main" href={link} target="_blank" rel="noreferrer">
            Open Claude’s sign-in page
          </a>
        </p>
      )}
      <div className="across code-row">
        <Field label="Claude shows a code at the end. Paste it here." value={code} onChange={setCode} />
        <Button submit>Finish signing in</Button>
      </div>
    </form>
  );
}

/** Claude's own sign-in. The code goes straight to Claude Code and is not kept. */
export function SignInForm({ signedIn }: { signedIn: boolean }) {
  const [progress, setProgress] = useState<Progress>({ kind: "resting" });
  const running = progress.kind === "running" && goesOn(progress.now);

  useEffect(() => {
    if (!running) return;
    const timer = setInterval(() => {
      call<SignIn>("GET", "/claude/sign-in").then(
        (now) => {
          setProgress((p) => (p.kind === "running" ? { ...p, now } : p));
          if (now.state === "done") refresh(["state"]);
        },
        // The banner says that nothing answers; the next look may.
        () => undefined,
      );
    }, LOOK_EVERY_MS);
    return () => clearInterval(timer);
  }, [running]);

  const start = async (): Promise<void> => {
    await send("POST", "/claude/sign-in", undefined, []);
    setProgress({ kind: "running", since: new Date().toISOString(), now: { state: "starting", link: null, message: null } });
  };

  if (progress.kind === "running") {
    switch (progress.now.state) {
      case "starting":
        return <Working what="Asking Claude for its sign-in page" since={Date.parse(progress.since)} />;
      case "waiting_for_code":
        return <CodeForm link={progress.now.link} />;
      case "checking":
        return <Working what="Checking the code with Claude" since={Date.parse(progress.since)} />;
      case "failed":
        return (
          <div className="stack">
            <p className="stuck">{progress.now.message ?? "The sign-in did not work."}</p>
            <p>
              <Button kind="main" onPress={start}>
                Try again
              </Button>
            </p>
          </div>
        );
      case "idle":
      case "done":
        break;
    }
  }
  return (
    <div className="across">
      <p className={signedIn ? "good" : ""}>{signedIn ? "Claude is signed in." : "Claude is not signed in yet."}</p>
      <Button kind={signedIn ? "second" : "main"} onPress={start}>
        {signedIn ? "Sign in again" : "Sign in to Claude"}
      </Button>
    </div>
  );
}
