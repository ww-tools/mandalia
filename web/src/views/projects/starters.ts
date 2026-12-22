/** The starting points for an empty project. The ids are the starter ids the kernel knows (CONTRACT.md). */
export const STARTERS = ['website', 'documentation', 'notes'] as const;
export type Starter = (typeof STARTERS)[number];
