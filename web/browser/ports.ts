// Each worker of the browser stage has a mock kernel of its own, on its own port, so one test's reset never touches
// another's. The config starts as many as there are workers; `kit.ts` points each test at its own.
export const PORT = 5181;
