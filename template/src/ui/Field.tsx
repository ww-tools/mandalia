import { useId } from "react";
import "./ui.css";

interface Props {
  label: string;
  value: string;
  onChange: (value: string) => void;
  type?: "text" | "number" | "date" | "email" | "password" | "search";
  /** Several lines. */
  long?: boolean;
  /** What is wrong and how to put it right. */
  error?: string;
}

/** A visible name over a box to type in. */
export function Field({ label, value, onChange, type = "text", long = false, error }: Props) {
  const id = useId();
  const shared = {
    id,
    value,
    className: error ? "field wrong" : "field",
    "aria-invalid": Boolean(error),
    "aria-describedby": error ? `${id}-error` : undefined,
  };
  return (
    <div className="labeled">
      <label className="small soft" htmlFor={id}>
        {label}
      </label>
      {long ? (
        <textarea {...shared} onChange={(e) => onChange(e.target.value)} />
      ) : (
        <input {...shared} type={type} onChange={(e) => onChange(e.target.value)} />
      )}
      {error && (
        <p id={`${id}-error`} className="small needs">
          {error}
        </p>
      )}
    </div>
  );
}
