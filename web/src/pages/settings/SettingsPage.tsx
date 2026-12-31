import { Link } from "../../../../vendor/petal/ui";
import { useMatches } from "../../../../vendor/petal/ui/scroller.ts";
import type { State } from "../../api/shapes.ts";
import { Under } from "../../app/under.tsx";
import { type Address, go, pageFor } from "../../data/url.ts";
import { Section } from "../../parts/Section.tsx";
import { isKey, keysOf } from "../../words/words.ts";
import { BackupSettings } from "./BackupSettings.tsx";
import { ClaudeSettings } from "./ClaudeSettings.tsx";
import { GitHubSettings } from "./GitHubSettings.tsx";
import { HoursSettings } from "./HoursSettings.tsx";
import { LookForm, NameField } from "./LookForm.tsx";
import { PhoneSettings } from "./PhoneSettings.tsx";
import { RuleSettings } from "./RuleSettings.tsx";
import "./settings.css";

const SECTIONS = {
  look: "You and the look",
  claude: "Claude and its use",
  hours: "Work hours",
  github: "GitHub",
  phone: "Phone",
  rules: "Automatic rules",
  backups: "Backups and updates",
} as const;

function LookSettings({ state }: { state: State }) {
  return (
    <>
      <Section name="Your name">
        <NameField settings={state.settings} />
      </Section>
      <LookForm settings={state.settings} row={Section} />
    </>
  );
}

function Body({ section, state }: { section: keyof typeof SECTIONS; state: State }) {
  switch (section) {
    case "look":
      return <LookSettings state={state} />;
    case "claude":
      return <ClaudeSettings state={state} />;
    case "hours":
      return <HoursSettings state={state} />;
    case "github":
      return <GitHubSettings />;
    case "phone":
      return <PhoneSettings />;
    case "rules":
      return <RuleSettings />;
    case "backups":
      return <BackupSettings />;
  }
}

export function SettingsPage({ section, state, address }: { section: string; state: State; address: Address }) {
  const open = isKey(SECTIONS, section) ? section : "look";
  // Beside the page where there is room, else a line above it.
  const above = useMatches("(max-width: 860px)");
  const sections = (
    <nav className="ways sections" aria-label="Settings">
      {keysOf(SECTIONS).map((key) => (
        <Link key={key} go={go} href={pageFor(address, `/settings/${key}`)} className="way" aria-current={key === open ? "page" : undefined}>
          {SECTIONS[key]}
        </Link>
      ))}
    </nav>
  );
  return (
    <main className="page settings">
      {above ? <Under>{sections}</Under> : sections}
      <div>
        <h1 className="unseen">{SECTIONS[open]}</h1>
        <Body section={open} state={state} />
      </div>
    </main>
  );
}
