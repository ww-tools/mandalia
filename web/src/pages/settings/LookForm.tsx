import { type ReactNode, useState } from "react";
import { type Look, Radios } from "../../../../vendor/petal/ui";
import type { Settings } from "../../api/types/Settings.ts";
import { saveSettings } from "../../data/settings.ts";
import { lightNow } from "../../look.ts";
import "./look.css";

/** The choices are Petal's; these are mandalia's words for them. */
const COLORS: Record<Look["colors"], string> = {
  "pink-and-cream": "Pink and cream",
  "gold-and-rose": "Gold and rose",
  strawberries: "Strawberries and cream",
  sage: "Sage and cream",
  plum: "Plum and blush",
  linen: "Linen and ink",
};
const LIGHT = { system: "Follow my computer", day: "By day", lamplight: "By lamplight" } as const;
const TYPEFACES: Record<Look["type"], string> = {
  averia: "Soft and bookish",
  alegreya: "Calligraphic",
  clear: "Clearest to read",
  round: "Round and friendly",
  system: "My computer’s own",
};
const TEXT_SIZE: Record<Look["size"], string> = { small: "Small", regular: "Regular", large: "Large", largest: "Largest" };
const MOVEMENT = { moving: "Follow my computer", still: "Always still" } as const;

function Swatch({ colors, light }: { colors: string; light: string }) {
  return (
    // Petal gives the usual set to the whole page only, so its swatch has a class of its own.
    <span className={colors === "pink-and-cream" ? "swatch usual" : "swatch"} data-colors={colors} data-light={light} aria-hidden="true">
      <i />
      <i />
      <i />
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
  return (
    <>
      <Row name="Colors" unnamed>
        <Radios
          label="Colors"
          words={COLORS}
          value={s.colors as Look["colors"]}
          onChoose={(colors) => void saveSettings({ colors })}
          draw={(key) => (
            <span className="shown">
              <Swatch colors={key} light={lightNow(s.light)} />
              {COLORS[key]}
            </span>
          )}
        />
      </Row>
      <Row name="Light" unnamed>
        <Radios label="Light" words={LIGHT} value={s.light as keyof typeof LIGHT} onChoose={(light) => void saveSettings({ light })} />
      </Row>
      <Row name="Size of the words" unnamed>
        <Radios label="Size of the words" words={TEXT_SIZE} value={s.text_size as Look["size"]} onChoose={(text_size) => void saveSettings({ text_size })} />
      </Row>
      <Row name="Typeface" unnamed>
        <Radios
          label="Typeface"
          words={TYPEFACES}
          value={s.typefaces as Look["type"]}
          onChoose={(typefaces) => void saveSettings({ typefaces })}
          draw={(key) => (
            <span className="face" data-type={key}>
              {TYPEFACES[key]}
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
