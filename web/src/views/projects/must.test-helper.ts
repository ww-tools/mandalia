// For tests: a value that must be there. Fails the test with a plain message, with no non-null assertion.
export function must<T>(value: T | undefined, what = 'value'): T {
  if (value === undefined) throw new Error(`The test expected a ${what}.`);
  return value;
}
