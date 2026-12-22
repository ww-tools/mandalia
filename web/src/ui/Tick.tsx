/** A checkbox with its words, pressed through the words as well as the box. */
export function Tick({ label, checked, onChange, describedBy }: { label: string; checked: boolean; onChange: (checked: boolean) => void; describedBy?: string }): React.JSX.Element {
  return (
    <label className="ui-tick">
      <input
        type="checkbox"
        checked={checked}
        aria-describedby={describedBy}
        onChange={(e) => {
          onChange(e.target.checked);
        }}
      />
      <span>{label}</span>
    </label>
  );
}
