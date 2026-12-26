import type { ReactNode } from "react";
import type { State } from "../../api/shapes.ts";
import { Banner } from "../../app/Banner.tsx";
import { NoticeLine } from "../../app/NoticeLine.tsx";
import { send } from "../../data/cache.ts";
import { notice } from "../../data/notice.ts";
import { saveSettings } from "../../data/settings.ts";
import { useStore } from "../../data/store.ts";
import { Peony } from "../../mark/Peony.tsx";
import { Button } from "../../ui/Button.tsx";
import { LookForm, NameField } from "../settings/LookForm.tsx";
import { SignInForm } from "../settings/SignInForm.tsx";
import "./setup.css";

function Part({ name, children }: { name: string; children: ReactNode }) {
  return (
    <section className="setup-part">
      <h2>{name}</h2>
      {children}
    </section>
  );
}

function LookRow({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="setup-look">
      <h3>{name}</h3>
      {children}
    </div>
  );
}

function Terms({ accepted }: { accepted: boolean }) {
  return (
    <>
      <p>
        Claude does the thinking and the building, on your own Claude plan. Read Anthropic’s{" "}
        <a href="https://www.anthropic.com/legal/consumer-terms" target="_blank" rel="noreferrer">
          terms
        </a>{" "}
        and its{" "}
        <a href="https://code.claude.com/docs/en/legal-and-compliance" target="_blank" rel="noreferrer">
          rules for Claude Code
        </a>
        .
      </p>
      {accepted ? (
        <p className="good">You agreed to them.</p>
      ) : (
        <p>
          <Button kind="main" onPress={() => send("POST", "/claude/terms", undefined, ["state"])}>
            I agree
          </Button>
        </p>
      )}
    </>
  );
}

function missing(state: State): string | null {
  if (state.settings.terms_accepted_at === null) return "Agree to Anthropic’s terms first.";
  return state.claude.signed_in ? null : "Sign in to Claude first.";
}

/** Everything that is needed before the first idea, on one page. */
export function SetupPage({ state }: { state: State }) {
  const { settings, claude } = state;
  const accepted = settings.terms_accepted_at !== null;
  const told = useStore(notice);
  const finish = async (): Promise<void> => {
    const first = missing(state);
    if (first === null) return saveSettings({ setup_done: true });
    notice.set({ message: first, fix: "" });
  };
  return (
    <div className="setup">
      <Banner state={{ ...state, claude: { ...claude, signed_in: true } }} />
      <main>
        <header>
          <Peony size={76} />
          <div>
            <h1>Welcome to mandalia</h1>
            <p>Tell it what you want to make, and it makes it. Four things first.</p>
          </div>
        </header>
        <div className="setup-parts">
          <div>
            <Part name="1. What should it call you?">
              <NameField settings={settings} />
            </Part>
            <Part name="2. Claude’s terms">
              <Terms accepted={accepted} />
            </Part>
            <Part name="3. Your Claude account">
              {accepted ? <SignInForm signedIn={claude.signed_in} /> : <p className="soft">This opens once you have agreed to the terms.</p>}
            </Part>
          </div>
          <div>
            <Part name="4. How it looks">
              <LookForm settings={settings} row={LookRow} />
            </Part>
          </div>
        </div>
        <footer>
          <Button kind="main" onPress={finish}>
            Start using mandalia
          </Button>
          <p className="soft">You can change all of this later in Settings.</p>
        </footer>
      </main>
      {told !== null && <NoticeLine />}
    </div>
  );
}
