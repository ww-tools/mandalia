// Every word for a value the engine stores. No screen names one of these values itself.
import type { Assignee } from "../api/types/Assignee.ts";
import type { CriterionKind } from "../api/types/CriterionKind.ts";
import type { LinkKind } from "../api/types/LinkKind.ts";
import type { Model } from "../api/types/Model.ts";
import type { Outcome } from "../api/types/Outcome.ts";
import type { PlanState } from "../api/types/PlanState.ts";
import type { Priority } from "../api/types/Priority.ts";
import type { ProductCard } from "../api/types/ProductCard.ts";
import type { Resolution } from "../api/types/Resolution.ts";
import type { RunState } from "../api/types/RunState.ts";
import type { Status } from "../api/types/Status.ts";
import type { StepKind } from "../api/types/StepKind.ts";
import type { TicketType } from "../api/types/TicketType.ts";

export type Words<K extends string> = Readonly<Record<K, string>>;

/** The words for some of the values, in the order they are named. */
export function only<K extends string>(words: Words<K>, keys: readonly NoInfer<K>[]): Record<K, string> {
  return Object.fromEntries(keys.map((key) => [key, words[key]])) as Record<K, string>;
}

export const STATUS: Words<Status> = {
  backlog: "Backlog",
  todo: "To do",
  in_progress: "In progress",
  in_review: "In review",
  needs_you: "Needs you",
  done: "Done",
};

export const PRIORITY: Words<Priority> = { highest: "Highest", high: "High", medium: "Medium", low: "Low", lowest: "Lowest" };
export const TYPE: Words<TicketType> = { epic: "Group", story: "Feature", task: "Task", bug: "Fix", subtask: "Part of a ticket" };
export const WHO: Words<Assignee> = { claude: "Claude", person: "You" };
export const SIZE: Words<"1" | "2" | "3" | "5" | "8"> = { "1": "1, tiny", "2": "2, small", "3": "3, medium", "5": "5, large", "8": "8, very large" };
export const RESOLUTION: Words<Resolution> = { done: "Finished", dropped: "Dropped", duplicate: "Same as another ticket" };

export const STEP: Words<StepKind> = {
  plan: "Working out the plan",
  tickets: "Writing the tickets",
  build: "Building it",
  check: "Running the checks",
  review: "Reading it over",
  merge: "Adding it to the product",
  release: "Starting the new version",
  version: "Giving it a version number",
  diagnose: "Finding out what went wrong",
  sort: "Sorting the backlog",
  fill: "Filling in what tickets lack",
  hunt: "Looking for speed-ups",
};

export const STEP_DONE: Words<StepKind> = {
  plan: "Worked out the plan",
  tickets: "Wrote the tickets",
  build: "Built it",
  check: "Ran the checks",
  review: "Read it over",
  merge: "Added it to the product",
  release: "Started the new version",
  version: "Gave it a version number",
  diagnose: "Looked for what went wrong",
  sort: "Sorted the backlog",
  fill: "Filled in what tickets lacked",
  hunt: "Looked for speed-ups",
};

export const OUTCOME: Words<Outcome> = {
  ok: "It went well.",
  work: "It was not right yet, so it was tried again.",
  environment: "The computer or the network got in the way.",
  usage: "It stopped because the Claude allowance ran low.",
  sign_in: "It stopped because Claude was signed out.",
  question: "It stopped to ask you something.",
  conflict: "Another ticket changed the same places first, so the two are being joined.",
  stopped: "It was stopped.",
};

export const MODEL: Words<Model> = {
  "claude-fable-5-2": "Fable\u00a05.2",
  "claude-opus-5-6": "Opus\u00a05.6",
  "claude-sonnet-5-6": "Sonnet\u00a05.6",
  "claude-haiku-5-5": "Haiku\u00a05.5",
};

export const CRITERION: Words<CriterionKind> = {
  screen: "Something to see on screen",
  test: "An automatic test",
  command: "A command that must work",
  judgement: "A matter of taste",
};

export const LINK_OUT: Words<LinkKind> = { depends_on: "Waits for", relates_to: "Goes with", duplicates: "Is the same as" };
export const LINK_IN: Words<LinkKind> = { depends_on: "Is needed by", relates_to: "Goes with", duplicates: "Is repeated by" };

export const CANNOT_START = "This cannot start: nothing under Finished when can be tried. Add something to see on screen.";

export const PLAN: Words<PlanState> = {
  interview: "Questions about the plan",
  planning: "The plan is being written",
  draft: "The plan is ready for you to read",
  ticketing: "The plan is being split into tickets",
  approved: "Approved",
  replaced: "Set aside",
  failed: "The plan got stuck",
};

export const RUN: Words<RunState> = {
  new: "Not built yet",
  starting: "Starting",
  running: "Running",
  stopped: "Stopped",
  broken: "Not working",
};

const USAGE: Record<string, string> = {
  // What the engine writes when Claude refuses without naming a limit.
  limit: "what Claude allows now",
  window: "what Claude allows now",
  five_hour: "the last five hours",
  seven_day: "this week",
  seven_day_opus: "this week with Opus",
  seven_day_sonnet: "this week with Sonnet",
};

export function usageName(name: string): string {
  return USAGE[name] ?? name.replaceAll("_", " ");
}

export function runSentence(p: ProductCard): string {
  if (p.run_state === "new" && p.plan_state !== null) return PLAN[p.plan_state];
  return RUN[p.run_state];
}

export function keysOf<K extends string>(words: Words<K>): K[] {
  return Object.keys(words) as K[];
}

export function isKey<K extends string>(words: Words<K>, value: string): value is K {
  return Object.hasOwn(words, value);
}

export function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** Such as "Rift Study and Notes use Nashor". */
export function whoUses(users: readonly string[], used: string): string {
  return `${listed(users)} ${users.length === 1 ? "uses" : "use"} ${used}`;
}

export function listed(items: readonly string[]): string {
  if (items.length < 2) return items.join("");
  return `${items.slice(0, -1).join(", ")} and ${items.at(-1) ?? ""}`;
}

/** The notes on a copy that come from changes someone made on GitHub, by how the engine begins them. */
export const noFitThere = (note: string | null): boolean => note?.startsWith("The changes on GitHub do not fit") === true;
export const changedThere = (note: string | null): boolean => noFitThere(note) || note?.startsWith("Something was changed on GitHub") === true;

/** "0.2.0", or "0.2.0 and 3 later changes" while work after it is already in use. */
export function versionLabel(version: string, later: number): string {
  return later === 0 ? version : `${version} and ${count(later, "later change")}`;
}
