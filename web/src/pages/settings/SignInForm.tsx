import { useEffect, useState } from "react";
import { call } from "../../api/client.ts";
import type { SignIn } from "../../api/shapes.ts";
import { attempt, refresh, send } from "../../data/cache.ts";
import { Button } from "../../ui/Button.tsx";
import { Form } from "../../ui/Form.tsx";
import { Working } from "../../ui/Working.tsx";

const LOOK_EVERY_MS = 1200;

type Progress = { kind: "resting" } | { kind: "running"; since: string; now: SignIn };

function goesOn(s: SignIn): boolean {
  return s.state === "starting" || s.state === "waiting_for_code" || s.state === "checking";
}

function CodeForm({ link }: { link: string | null }) {
  const [code, setCode] = useState("");
  const submit = async (): Promise<void> => {
    if (code.trim() !== "") await attempt(send("POST", "/claude/sign-in/code", { code: code.trim() }, []));
  };
  return (
    <Form className="stack" onSend={submit}>
      {link !== null && (
        <p>
          <a className="button main" href={link} target="_blank" rel="noreferrer">
            Open Claude’s sign-in page
          </a>
        </p>
      )}
      <label htmlFor="code">Claude shows a code at the end. Paste it here.</label>
      <div className="across code-row">
        <input id="code" className="field" value={code} onChange={(event) => setCode(event.target.value)} autoComplete="off" spellCheck={false} />
        <button type="submit" className="button">
          Finish signing in
        </button>
      </div>
    </Form>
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
        return <Working step="Asking Claude for its sign-in page" since={progress.since} />;
      case "waiting_for_code":
        return <CodeForm link={progress.now.link} />;
      case "checking":
        return <Working step="Checking the code with Claude" since={progress.since} />;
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
