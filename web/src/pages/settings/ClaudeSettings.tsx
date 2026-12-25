import type { State } from "../../api/shapes.ts";
import { send } from "../../data/cache.ts";
import { saveSettings } from "../../data/settings.ts";
import { Button } from "../../ui/Button.tsx";
import { Help } from "../../ui/Help.tsx";
import { SelectBox } from "../../ui/SelectBox.tsx";
import { day, until } from "../../words/time.ts";
import { count } from "../../words/words.ts";
import { Section } from "./Section.tsx";
import { SignInForm } from "./SignInForm.tsx";

const KEPT = [0, 10, 20, 30, 40, 50, 60, 70, 80];

export function ClaudeSettings({ state }: { state: State }) {
  const { settings, claude } = state;
  const kept = [...new Set([...KEPT, settings.reserve_percent])].sort((a, b) => a - b);
  return (
    <>
      <Section name="Sign-in">
        <SignInForm signedIn={claude.signed_in} />
        {claude.ends_at !== null && <p className="soft">It lasts until {day(claude.ends_at)}.</p>}
      </Section>
      <Section
        name={
          <>
            Kept free for you{" "}
            <Help about="what is kept free">
              Your Claude plan has a limit for every five hours and for every week. mandalia stops before it reaches this part, so that you can still use Claude
              yourself.
            </Help>
          </>
        }>
        <div className="narrow">
          <SelectBox
            label="Part of your Claude use kept free"
            quiet={false}
            value={settings.reserve_percent}
            onPick={(v) => void saveSettings({ reserve_percent: Number(v) })}>
            {kept.map((n) => (
              <option key={n} value={n}>
                {n === 0 ? "Nothing, use all of it" : `${n}% of each limit`}
              </option>
            ))}
          </SelectBox>
        </div>
        {settings.use_reserve_until !== null && <p>You let mandalia use this part too until {until(settings.use_reserve_until)}.</p>}
      </Section>
      <Section name="Tickets built at once">
        <div className="narrow">
          <SelectBox
            label="Tickets built at once"
            quiet={false}
            value={settings.tickets_at_once}
            onPick={(v) => void saveSettings({ tickets_at_once: Number(v) })}>
            {[0, 1, 2, 3, 4, 6, 8, 12].map((n) => (
              <option key={n} value={n}>
                {n === 0 ? "As many as this computer can carry" : count(n, "ticket")}
              </option>
            ))}
          </SelectBox>
        </div>
      </Section>
      <Section name="All work">
        <div className="across">
          <p>{settings.paused ? "All work is paused. Products that are running stay open." : "Work goes on by itself."}</p>
          <Button onPress={() => send("POST", settings.paused ? "/resume" : "/pause", undefined, ["state"])}>
            {settings.paused ? "Go on with the work" : "Pause all work"}
          </Button>
        </div>
      </Section>
    </>
  );
}
