import { type CSSProperties, type ReactNode, useState, useSyncExternalStore } from "react";
import tokens from "../../../../vendor/petal/tokens.css?raw";
import { type Look, lookChoices, Radios } from "../../../../vendor/petal/ui";
import type { Settings } from "../../api/types/Settings.ts";
import { saveSettings } from "../../data/settings.ts";
import { lightNow } from "../../look.ts";
import { serifOf, usualColors } from "./petalSamples.ts";
import "./look.css";

const LIGHT = { system: "Follow my computer", day: "By day", lamplight: "By lamplight" } as const;
const MOVEMENT = { moving: "Follow my computer", still: "Always still" } as const;

/** Day or lamplight as the page is now, also when the computer changes while the page is open. */
function useLightNow(light: string) {
  return useSyncExternalStore(
    (tell) => {
      const computer = matchMedia("(prefers-color-scheme: dark)");
      computer.addEventListener("change", tell);
      return () => computer.removeEventListener("change", tell);
    },
    () => lightNow(light),
  );
}

/** The usual colors lie around every sample, so that what a theme leaves out is not taken from the page's theme. */
function Swatch({ colors, light }: { colors: string; light: "day" | "lamplight" }) {
  return (
    <span className="swatch" style={usualColors(tokens, light) as CSSProperties} aria-hidden="true">
      <span data-colors={colors} data-light={light}>
        <i />
        <i />
        <i />
      </span>
    </span>
  );
}

interface Props {
  settings: Settings;
  /** How one named row is laid out; setup and Settings differ in this only. */
  row: (props: { name: string; unnamed?: boolean; children: ReactNode }) => ReactNode;
}

/** Every choice shows at once, on the whole page. */
export function LookForm({ settings: s, row: Row }: Props) {
  const light = useLightNow(s.light);
  return (
    <>
      <Row name="Colors" unnamed>
        <Radios
          label="Colors"
          words={lookChoices.colors}
          value={s.colors as Look["colors"]}
          onChoose={(colors) => void saveSettings({ colors })}
          draw={(key) => (
            <span className="shown">
              <Swatch colors={key} light={light} />
              {lookChoices.colors[key]}
            </span>
          )}
        />
      </Row>
      <Row name="Light" unnamed>
        <Radios label="Light" words={LIGHT} value={s.light as keyof typeof LIGHT} onChoose={(light) => void saveSettings({ light })} />
      </Row>
      <Row name="Size of the words" unnamed>
        <Radios
          label="Size of the words"
          words={lookChoices.size}
          value={s.text_size as Look["size"]}
          onChoose={(text_size) => void saveSettings({ text_size })}
        />
      </Row>
      <Row name="Typeface" unnamed>
        <Radios
          label="Typeface"
          words={lookChoices.type}
          value={s.typefaces as Look["type"]}
          onChoose={(typefaces) => void saveSettings({ typefaces })}
          draw={(key) => (
            <span className="face" style={{ fontFamily: serifOf(tokens, key) }}>
              {lookChoices.type[key]}
            </span>
          )}
        />
      </Row>
      <Row name="Movement" unnamed>
        <Radios label="Movement" words={MOVEMENT} value={s.still ? "still" : "moving"} onChoose={(m) => void saveSettings({ still: m === "still" })} />
      </Row>
    </>
  );
}

export function NameField({ settings }: { settings: Settings }) {
  const [name, setName] = useState(settings.person_name);
  return (
    <input /* petal: Field has no placeholder, and its name is beside it */
      className="field name-field"
      aria-label="Your name"
      placeholder="Your name, or nothing"
      maxLength={40}
      autoComplete="given-name"
      value={name}
      onChange={(event) => setName(event.target.value)}
      onBlur={() => name !== settings.person_name && void saveSettings({ person_name: name.trim() })}
    />
  );
}
