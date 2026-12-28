/** For a form that has just appeared: the keyboard goes to its first box. Petal's `Field` cannot be asked to. */
export function focusFirst(form: HTMLFormElement | null): void {
  form?.querySelector<HTMLElement>("input, textarea")?.focus();
}
