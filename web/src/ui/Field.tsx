import { useId } from 'react';
import type { InputHTMLAttributes, ReactNode, TextareaHTMLAttributes } from 'react';

interface FieldBase {
  label: ReactNode;
  /** A sentence under the field. */
  help?: ReactNode;
  /** Shown beside the field when the value is refused. Linked with aria-describedby. */
  error?: ReactNode;
  /** Draws the value in the literal-command face (a path, a command). */
  mono?: boolean;
}

export type TextFieldProps = FieldBase & Omit<InputHTMLAttributes<HTMLInputElement>, 'className' | 'children'> & { multiline?: false };
export type TextAreaProps = FieldBase & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, 'className' | 'children'> & { multiline: true };

/** A labelled field. The label is always a real <label>; help and error are tied to the control. */
export function Field(props: TextFieldProps | TextAreaProps): React.JSX.Element {
  const id = useId();
  const helpId = `${id}-help`;
  const errId = `${id}-error`;
  const { label, help, error, mono, ...rest } = props;
  const describedBy = [help === undefined ? '' : helpId, error === undefined ? '' : errId].filter(Boolean).join(' ') || undefined;
  const common = {
    id,
    'aria-describedby': describedBy,
    'aria-invalid': error === undefined ? undefined : true,
    className: `ui-field__control${mono === true ? ' ui-field__control--mono' : ''}`,
  };
  let control: React.JSX.Element;
  if (props.multiline === true) {
    const { multiline: _m, ...area } = rest as Omit<TextAreaProps, keyof FieldBase>;
    control = <textarea rows={4} {...area} {...common} />;
  } else {
    const { multiline: _m, ...input } = rest as Omit<TextFieldProps, keyof FieldBase>;
    control = <input type="text" {...input} {...common} />;
  }
  return (
    <div className="ui-field">
      <label htmlFor={id} className="ui-field__label">
        {label}
      </label>
      {control}
      {help !== undefined && (
        <p id={helpId} className="ui-field__help">
          {help}
        </p>
      )}
      {error !== undefined && (
        <p id={errId} className="ui-field__error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
