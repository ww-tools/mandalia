import { useState } from "react";

interface Props {
  label: string;
  value: string;
  /** Changes when someone else changes the thing being edited. */
  version: number;
  /** True when it was saved. Otherwise the words stay, so that nothing typed is lost. */
  onSave: (text: string, version: number) => Promise<boolean>;
  className?: string;
  placeholder?: string;
  /** One line: Enter saves. */
  single?: boolean;
}

interface Draft {
  text: string;
  /** What the person was looking at when they began. */
  version: number;
}

/** Words that can be changed where they stand. Leaving the field saves them. */
export function EditableText({ label, value, version, onSave, className = "", placeholder, single = false }: Props) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const save = async (): Promise<void> => {
    if (draft === null) return;
    if (draft.text === value || (await onSave(draft.text, draft.version))) setDraft(null);
  };
  return (
    <textarea
      className={`editable ${className}`}
      aria-label={label}
      rows={1}
      placeholder={placeholder}
      value={draft?.text ?? value}
      onChange={(event) => {
        const text = single ? event.target.value.replaceAll("\n", " ") : event.target.value;
        setDraft((d) => ({ text, version: d?.version ?? version }));
      }}
      onBlur={() => void save()}
      onKeyDown={(event) => {
        if (event.key === "Escape" && draft !== null) {
          event.stopPropagation();
          setDraft(null);
        }
        if (event.key === "Enter" && (single || event.ctrlKey || event.metaKey)) {
          event.preventDefault();
          event.currentTarget.blur();
        }
      }}
    />
  );
}
