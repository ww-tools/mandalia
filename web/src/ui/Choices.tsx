import type { Ask } from "../api/types/Ask.ts";
import "./choices.css";

interface Props {
  ask: Ask;
  /** The answer already given, if any. */
  chosen?: string | null;
  busy: boolean;
  onChoose: (position: number, label: string) => void;
}

/** Answers to press. Each says what it leads to, and the recommended one says so. */
export function Choices({ ask, chosen = null, busy, onChoose }: Props) {
  return (
    <ul className="choices">
      {ask.options.map((option, i) => (
        <li key={option.label}>
          <button
            type="button"
            className="choice"
            aria-disabled={busy}
            aria-pressed={chosen === option.label}
            onClick={() => !busy && onChoose(i, option.label)}>
            <strong>{option.label}</strong>
            <span className="effect">{option.effect}</span>
            {i === ask.recommended && <em className="small needs">recommended</em>}
          </button>
        </li>
      ))}
    </ul>
  );
}
