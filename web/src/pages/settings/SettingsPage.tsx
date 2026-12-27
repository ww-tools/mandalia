import type { State } from "../../api/shapes.ts";
import { type Address, pageFor } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";
import { isKey, keysOf } from "../../words/words.ts";
import { BackupSettings } from "./BackupSettings.tsx";
import { ClaudeSettings } from "./ClaudeSettings.tsx";
import { GitHubSettings } from "./GitHubSettings.tsx";
import { LookForm, NameField } from "./LookForm.tsx";
import { ProductSettings } from "./ProductSettings.tsx";
import { RuleSettings } from "./RuleSettings.tsx";
import { Section } from "./Section.tsx";
import "./settings.css";

const SECTIONS = {
  look: "You and the look",
  claude: "Claude and its use",
  github: "GitHub",
  products: "Products",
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

function Body({ section, state, address }: { section: keyof typeof SECTIONS; state: State; address: Address }) {
  switch (section) {
    case "look":
      return <LookSettings state={state} />;
    case "claude":
      return <ClaudeSettings state={state} />;
    case "github":
      return <GitHubSettings />;
    case "products":
      return <ProductSettings state={state} address={address} />;
    case "rules":
      return <RuleSettings />;
    case "backups":
      return <BackupSettings />;
  }
}

export function SettingsPage({ section, state, address }: { section: string; state: State; address: Address }) {
  const open = isKey(SECTIONS, section) ? section : "look";
  return (
    <main className="page settings">
      <nav className="tabs" aria-label="Settings">
        {keysOf(SECTIONS).map((key) => (
          <Link key={key} to={pageFor(address, `/settings/${key}`)} className="tab" current={key === open}>
            {SECTIONS[key]}
          </Link>
        ))}
      </nav>
      <div>
        <h1 className="unseen">{SECTIONS[open]}</h1>
        <Body section={open} state={state} address={address} />
      </div>
    </main>
  );
}
