import type { ButtonHTMLAttributes } from 'react';

export type ButtonVariant = 'main' | 'second' | 'text';

export interface ButtonProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'className'> {
  /** main: the fill of the button colour; second: a soft tint of the surface; text: no fill, drawn underline. */
  variant?: ButtonVariant;
  /** A second button on the pink needs-you box has its own tint. */
  onNeed?: boolean;
  /** Buttons in one column share one width, so their edges line up. */
  block?: boolean;
}

/** Flat, borderless, at least 44 px tall. Hover is a colour change; focus is a 2 px ring. */
export function Button({ variant = 'main', onNeed = false, block = false, type = 'button', ...rest }: ButtonProps): React.JSX.Element {
  const cls = ['ui-btn', `ui-btn--${variant}`, onNeed && variant === 'second' ? 'ui-btn--on-need' : '', block ? 'ui-btn--block' : '']
    .filter(Boolean)
    .join(' ');
  return <button type={type} className={cls} {...rest} />;
}
