import "./switch.css";

/** A setting that is on or off at once, with its name for a screen reader: the words beside it say it to the eye. */
export function Switch({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <label className="switch">
      <input type="checkbox" role="switch" aria-label={label} aria-checked={on} checked={on} onChange={(e) => onChange(e.target.checked)} />
    </label>
  );
}
