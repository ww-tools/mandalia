import { type ReactNode, useState } from "react";
import type { Settings } from "../../api/types/Settings.ts";
import { saveSettings } from "../../data/settings.ts";
import { COLORS, LIGHT, lightNow, TEXT_SIZE, TYPEFACES } from "../../theme/look.ts";
import { Radios } from "../../ui/Radios.tsx";
import "./look.css";

const MOVEMENT = { moving: "Follow my computer", still: "Always still" } as const;

function Swatch({ colors, light }: { colors: string; light: string }) {
  return (
    <span className="swatch" data-colors={colors} data-light={light} aria-hidden="true">
      <i />
      <i />
      <i />
    </span>
  );
}

interface Props {
  settings: Settings;
  /** How one named row is laid out; setup and Settings differ in this only. */
  row: (props: { name: string; children: ReactNode }) => ReactNode;
}

/** Every choice shows at once, on the whole page. */
export function LookForm({ settings: s, row: Row }: Props) {
  return (
    <>
      <Row name="Colors">
        <Radios
          name="Colors"
          words={COLORS}
          value={s.colors}
          onChoose={(colors) => void saveSettings({ colors })}
          show={(key) => (
            <>
              <Swatch colors={key} light={lightNow(s.light)} />
              {COLORS[key]}
            </>
          )}
        />
      </Row>
      <Row name="Light">
        <Radios name="Light" words={LIGHT} value={s.light} onChoose={(light) => void saveSettings({ light })} />
      </Row>
      <Row name="Size of the words">
        <Radios name="Size of the words" words={TEXT_SIZE} value={s.text_size} onChoose={(text_size) => void saveSettings({ text_size })} />
      </Row>
      <Row name="Typeface">
        <Radios
          name="Typeface"
          words={TYPEFACES}
          value={s.typefaces}
          onChoose={(typefaces) => void saveSettings({ typefaces })}
          show={(key) => (
            <span className="face" data-type={key}>
              {TYPEFACES[key]}
            </span>
          )}
        />
      </Row>
      <Row name="Movement">
        <Radios name="Movement" words={MOVEMENT} value={s.still ? "still" : "moving"} onChoose={(m) => void saveSettings({ still: m === "still" })} />
      </Row>
    </>
  );
}

export function NameField({ settings }: { settings: Settings }) {
  const [name, setName] = useState(settings.person_name);
  return (
    <input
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
