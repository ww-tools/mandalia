import { type ReactNode, useId } from "react";
import { keysOf, type Words } from "../words/words.ts";
import "./radios.css";

interface Props<K extends string> {
  name: string;
  words: Words<K>;
  value: string;
  onChoose: (value: K) => void;
  /** How one choice looks. Its name in plain words when left out. */
  show?: (value: K) => ReactNode;
}

/** All the choices at once, for when seeing them is the point. The name is read aloud; show it beside them. */
export function Radios<K extends string>({ name, words, value, onChoose, show }: Props<K>) {
  const id = useId();
  return (
    <fieldset className="radios" aria-label={name}>
      {keysOf(words).map((key) => (
        <label key={key}>
          <input type="radio" className="unseen" name={id} checked={value === key} onChange={() => onChoose(key)} />
          {show === undefined ? words[key] : show(key)}
        </label>
      ))}
    </fieldset>
  );
}
