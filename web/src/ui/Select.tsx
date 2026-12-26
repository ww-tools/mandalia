import { isKey, keysOf, type Words } from "../words/words.ts";
import { SelectBox } from "./SelectBox.tsx";

interface Props<K extends string> {
  label: string;
  words: Words<K>;
  value: K | "";
  onChoose: (value: K) => void;
  /** Shown first, for "nothing chosen". */
  empty?: string;
  onClear?: () => void;
  quiet?: boolean;
  /** Only these are offered. */
  only?: readonly K[];
}

/** One of a fixed set of values. The label is read aloud; show it with `Labeled`. */
export function Select<K extends string>({ label, words, value, onChoose, empty, onClear, quiet = false, only }: Props<K>) {
  const pick = (chosen: string): void => {
    if (isKey(words, chosen)) onChoose(chosen);
    else onClear?.();
  };
  return (
    <SelectBox label={label} value={value} quiet={quiet} onPick={pick}>
      {empty !== undefined && <option value="">{empty}</option>}
      {(only ?? keysOf(words)).map((key) => (
        <option key={key} value={key}>
          {words[key]}
        </option>
      ))}
    </SelectBox>
  );
}

interface NamedProps {
  label: string;
  options: readonly { id: number; name: string }[];
  value: number | null;
  onChoose: (id: number | null) => void;
  empty: string;
  quiet?: boolean;
}

/** One of the things the person named: a milestone, an area, a release. */
export function NamedSelect({ label, options, value, onChoose, empty, quiet = false }: NamedProps) {
  return (
    <SelectBox label={label} value={value ?? ""} quiet={quiet} onPick={(chosen) => onChoose(chosen === "" ? null : Number(chosen))}>
      <option value="">{empty}</option>
      {options.map((o) => (
        <option key={o.id} value={o.id}>
          {o.name}
        </option>
      ))}
    </SelectBox>
  );
}
