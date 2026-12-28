import { type FocusEvent, type KeyboardEvent, useRef, useState } from "react";
import { Field } from "../../../vendor/petal/ui";

interface Props {
  label: string;
  /** The day as saved, YYYY-MM-DD, or "" for none. */
  value: string;
  /** Saves a whole day, or null when the person emptied the field. */
  onSave: (day: string | null) => Promise<unknown>;
}

/**
 * A day that is saved when the field is left or on Enter, not while it is typed: half a date reads as
 * empty, and a year on its way reads as the year 2. One picked in the calendar is saved at once.
 */
export function DateField({ label, value, onSave }: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  const [wrong, setWrong] = useState(false);
  const typed = useRef(false);

  const commit = async (input: HTMLInputElement): Promise<void> => {
    typed.current = false;
    const day = input.value;
    const half = input.validity.badInput || (day !== "" && day < "1000");
    setWrong(half);
    if (half || day === value) return setDraft(null);
    await onSave(day === "" ? null : day);
    // Not when another day was typed meanwhile.
    setDraft((now) => (now === day ? null : now));
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it only hears the field inside it, which tells neither of these itself
    <div
      onKeyDown={(event: KeyboardEvent) => {
        if (!(event.target instanceof HTMLInputElement)) return;
        if (event.key === "Enter") void commit(event.target);
        else typed.current = true;
      }}
      onBlur={(event: FocusEvent) => {
        // Still the active one when it is the window that was left: the date is not finished then.
        if (event.target instanceof HTMLInputElement && document.activeElement !== event.target) void commit(event.target);
      }}>
      <Field
        type="date"
        label={label}
        value={draft ?? value}
        error={wrong ? "Not a whole date. The day is as before." : undefined}
        onChange={(day) => {
          setDraft(day);
          setWrong(false);
          // Without a key it came from the calendar.
          const input = document.activeElement;
          if (!typed.current && input instanceof HTMLInputElement) void commit(input);
        }}
      />
    </div>
  );
}
