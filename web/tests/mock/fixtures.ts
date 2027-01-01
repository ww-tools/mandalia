// A busy day: three products, tickets in every state, questions, one plan being asked about and one to read.

import type { GitHub, Phone, PlanDetail, ProductDetail, State, TicketDetail } from "../../src/api/shapes.ts";
import type { AreaRow } from "../../src/api/types/AreaRow.ts";
import type { Attachment } from "../../src/api/types/Attachment.ts";
import type { Attempt } from "../../src/api/types/Attempt.ts";
import type { Event } from "../../src/api/types/Event.ts";
import type { MilestoneRow } from "../../src/api/types/MilestoneRow.ts";
import type { ProductCard } from "../../src/api/types/ProductCard.ts";
import type { Question } from "../../src/api/types/Question.ts";
import type { Release } from "../../src/api/types/Release.ts";
import type { RuleRow } from "../../src/api/types/RuleRow.ts";
import type { SavedView } from "../../src/api/types/SavedView.ts";
import type { Schedule } from "../../src/api/types/Schedule.ts";
import type { Ticket } from "../../src/api/types/Ticket.ts";
import { planDetails } from "./plans.ts";

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
export const ago = (minutes: number): string => new Date(Date.now() - minutes * MINUTE).toISOString();
const daysAgo = (days: number): string => ago(days * 24 * 60);
const date = (inDays: number): string => new Date(Date.now() + inDays * DAY).toISOString().slice(0, 10);

function product(p: Partial<ProductCard> & Pick<ProductCard, "id" | "key" | "slug" | "name" | "idea">): ProductCard {
  return {
    old_keys: [],
    old_slugs: [],
    folder: null,
    folder_due: false,
    kind: "app",
    run_state: "running",
    internet: false,
    sources: [],
    publish_auto: false,
    public_url: null,
    github: true,
    github_url: null,
    github_public: false,
    github_sent_at: null,
    github_note: null,
    main_commit: "a1",
    released_commit: "a1",
    folder_note: null,
    crashes: 0,
    created_at: daysAgo(21),
    updated_at: ago(40),
    open: 0,
    done: 0,
    needs_you: 0,
    plan_id: null,
    plan_state: null,
    sorting: false,
    hunting: false,
    hunted_at: null,
    hunts_itself: true,
    version: null,
    later: 0,
    itself: false,
    ...p,
  };
}

type Given = Partial<Ticket> & Pick<Ticket, "number" | "title" | "status">;

/** The rest of each ticket's fields: its version, its area, in how many days it is due (a finished one was due the day it closed), and its description. */
const FIELDS: Record<string, [release: number, area: number, due: number, body: string]> = {
  "PDF-1": [1, 1, 0, "A PDF file that is dragged onto the page is read and listed."],
  "PDF-2": [1, 1, 0, "Each file in the list has a small picture of its first page, so it is easy to tell apart."],
  "PDF-3": [1, 6, 0, "The files can be dragged up and down. The finished file follows that order."],
  "PDF-4": [1, 2, 0, "One press puts all the files into one, in the order shown."],
  "PDF-5": [2, 1, 0, "A file that cannot be read is named, with what to do about it."],
  "PDF-6": [3, 2, 0, "The finished file goes to the Documents folder under a name that says when it was made."],
  "PDF-7": [2, 6, 0, "The pages would turn dark in the evening. It was not wanted after all."],
  "PDF-8": [3, 2, 2, ""],
  "PDF-9": [3, 1, 1, "A file of more than 100 MB stops partway and nothing is saved. It should be put together like any other."],
  "PDF-10": [3, 6, 3, "Before the files are put together, the person says which pages of each one to keep."],
  "PDF-11": [3, 6, 5, "A page that was scanned sideways can be turned upright before saving."],
  "PDF-12": [3, 2, 4, "Before saving, say about how large the finished file will be."],
  "PDF-13": [3, 2, 6, "The person can give a password that is then needed to open the finished file."],
  "PDF-14": [3, 1, -1, "Scan two pages on the office scanner and put them together here."],
  "PDF-15": [3, 2, 9, "The next time, start in the folder where the last file was saved."],
  "PDF-16": [3, 1, 10, "Photos can be added too, and each one becomes a page."],
  "PDF-17": [3, 2, 10, "Everything it takes to make one file out of several."],
  "BOOK-1": [4, 3, 0, "Every member sees the books that were suggested for next month."],
  "BOOK-2": [4, 4, 0, "A second vote by the same member replaces the first."],
  "BOOK-3": [5, 5, 0, "When voting ends, the book with the most votes is shown to everyone."],
  "BOOK-4": [5, 5, 2, "Members learn which book won without having to open the page."],
  "BOOK-5": [5, 3, 1, "A member types a title or an author and adds the book to the list."],
  "BOOK-6": [5, 4, 4, "Whoever starts a vote says on which day it closes."],
  "BOOK-7": [5, 3, 3, "Names that start with an accented letter end up after Z in the list."],
  "BOOK-8": [5, 5, 5, "Earlier winners and their votes can still be looked at."],
  "BOOK-9": [5, 3, 6, "Show the cover beside each book in the list."],
  "BOOK-10": [5, 4, 8, "Someone who is not a member can see the books but cannot vote."],
};

/** What a finished ticket brought, in plain words. */
const NEW: Record<string, string> = {
  "PDF-1": "PDF files can be dragged onto the page.",
  "PDF-2": "Each file shows a small picture of its first page.",
  "PDF-3": "The files can be put in any order.",
  "PDF-4": "Two PDFs can be joined into one.",
  "PDF-5": "A file that cannot be read is named, with what to do.",
  "PDF-6": "The finished file is saved to Documents, named by the day.",
};

// PDF-8 writes its own description, further down.
function ticket(product_id: number, prefix: string, t: Given): Ticket {
  const done = t.status === "done";
  const key = `${prefix}-${t.number}`;
  const [release_id, component_id, due, body] = FIELDS[key] ?? [null, null, 0, ""];
  return {
    id: product_id * 100 + t.number,
    product_id,
    key,
    type: "task",
    body,
    resolution: done ? "done" : null,
    priority: "medium",
    assignee: "claude",
    reporter: "person",
    estimate: 2,
    due_on: t.closed_at?.slice(0, 10) ?? date(due),
    component_id,
    // The first milestone's day is past: it holds only finished work, except in the second product.
    milestone_id: product_id * 10 + (t.number <= (product_id === 1 ? 7 : 9) ? 1 : 2),
    release_id,
    release_by_person: false,
    parent_id: null,
    rank: t.number,
    labels: [],
    takes: null,
    old_keys: [],
    criteria: [{ kind: "screen", text: t.title, run: null }],
    plain_summary: done ? (NEW[key] ?? "It is in the product now.") : null,
    hold_until: null,
    hold_reason: null,
    merged_commit: done ? "c0ffee" : null,
    version: 3,
    created_at: daysAgo(18),
    updated_at: ago(t.number * 95),
    started_at: null,
    closed_at: null,
    waits_for: [],
    cannot_start: false,
    lacks: [],
    parked: t.status === "backlog",
    working_on: null,
    working_model: null,
    working_since: null,
    progress: null,
    ...t,
  };
}

const PDF: Given[] = [
  { number: 1, title: "Read PDF files that are dropped on the page", status: "done", type: "story", started_at: daysAgo(16), closed_at: daysAgo(15) },
  { number: 2, title: "Show the first page of each file as a small picture", status: "done", type: "story", started_at: daysAgo(15), closed_at: daysAgo(13.2) },
  { number: 3, title: "Change the order by dragging", status: "done", type: "story", started_at: daysAgo(13), closed_at: daysAgo(11) },
  {
    number: 4,
    title: "Put the files together into one",
    status: "done",
    type: "story",
    priority: "high",
    estimate: 5,
    started_at: daysAgo(11),
    closed_at: daysAgo(8),
  },
  { number: 5, title: "Say it plainly when a file is damaged", status: "done", type: "bug", started_at: daysAgo(6), closed_at: daysAgo(4.5) },
  { number: 6, title: "Save the finished file to the Documents folder", status: "done", started_at: daysAgo(4), closed_at: daysAgo(1.5) },
  {
    number: 7,
    title: "Dark pages for reading at night",
    status: "done",
    resolution: "dropped",
    merged_commit: null,
    plain_summary: null,
    closed_at: daysAgo(3),
  },
  {
    number: 8,
    title: "Add page numbers to the finished file",
    status: "in_progress",
    type: "story",
    priority: "high",
    estimate: 3,
    started_at: ago(7),
    working_on: "build",
    working_model: "claude-sonnet-5-6",
    working_since: ago(7.4),
    progress: "Writing the test for the page number at the bottom right",
    body: "Every page of the finished file gets its number at the bottom.\n\nThe person can turn this off before saving.",
    labels: ["saving", "first version"],
    criteria: [
      { kind: "screen", text: "The finished file shows 1, 2, 3 at the bottom of its pages.", run: null },
      { kind: "test", text: "Numbers go on from one file to the next.", run: "numbers continue across files" },
      { kind: "judgement", text: "The number does not cover anything on the page.", run: null },
    ],
  },
  {
    number: 9,
    title: "Files larger than 100 MB stop halfway",
    status: "in_review",
    type: "bug",
    priority: "highest",
    estimate: 3,
    started_at: ago(64),
    working_on: "review",
    working_model: "claude-opus-5-6",
    working_since: ago(2.2),
    progress: "Trying a file of 240 MB",
  },
  {
    number: 10,
    title: "Choose which pages to keep from each file",
    status: "needs_you",
    type: "story",
    priority: "high",
    estimate: 5,
    started_at: daysAgo(1.2),
  },
  { number: 11, title: "Turn pages that lie on their side", status: "todo", type: "story", priority: "high", waits_for: ["PDF-8"] },
  { number: 12, title: "Show how large the finished file will be", status: "todo", estimate: 1 },
  { number: 13, title: "Protect the finished file with a password", status: "todo", type: "story", estimate: 5, waits_for: ["PDF-8", "PDF-9"] },
  { number: 14, title: "Try it with the scanner in the office", status: "todo", assignee: "person", estimate: 1 },
  { number: 15, title: "Remember the folder that was used last", status: "backlog", estimate: 1, reporter: "mandalia", labels: ["found-while-building"] },
  { number: 16, title: "Join pictures as well as PDF files", status: "backlog", type: "story", priority: "low", estimate: 5 },
  { number: 17, title: "Putting files together", status: "in_progress", type: "epic", estimate: null },
];

const BOOK: Given[] = [
  { number: 1, title: "A list of the books that were suggested", status: "done", type: "story", started_at: daysAgo(9), closed_at: daysAgo(7) },
  { number: 2, title: "Each member votes once", status: "done", type: "story", started_at: daysAgo(6.5), closed_at: daysAgo(5) },
  { number: 3, title: "Show the winner when the vote closes", status: "done", type: "story", started_at: daysAgo(3), closed_at: ago(200) },
  { number: 4, title: "Send the result by email", status: "needs_you", type: "story", estimate: 3, started_at: ago(300) },
  {
    number: 5,
    title: "Suggest a book by its title or its author",
    status: "in_progress",
    type: "story",
    estimate: 3,
    started_at: ago(22),
    working_on: "check",
    working_since: ago(0.6),
    progress: "38 of 52 tests",
  },
  { number: 6, title: "Close the vote on a chosen day", status: "todo", type: "story", waits_for: ["BOOK-5"] },
  {
    number: 7,
    title: "Names with accents are sorted wrongly",
    status: "todo",
    type: "bug",
    priority: "low",
    estimate: 1,
    reporter: "mandalia",
    labels: ["found-while-building"],
  },
  { number: 8, title: "Keep the votes of earlier months", status: "backlog", type: "story" },
  { number: 9, title: "A picture of each book’s cover", status: "backlog", priority: "lowest" },
  {
    number: 10,
    title: "Let guests look without voting",
    status: "in_review",
    type: "story",
    started_at: ago(130),
    hold_until: new Date(Date.now() + 9 * MINUTE).toISOString(),
    hold_reason: "The network did not answer.",
  },
];

const REVIEW = 1084;

const steps = (id: number): [Attempt, Attempt, Attempt] => {
  const base: Attempt = {
    id: id * 10,
    product_id: 1,
    plan_id: null,
    ticket_id: id,
    kind: "build",
    state: "finished",
    outcome: "ok",
    model: "claude-sonnet-5-6",
    fresh: false,
    returned: true,
    detail: null,
    fingerprint: null,
    progress: null,
    findings: null,
    input_commit: null,
    output_commit: null,
    started_at: ago(95),
    last_progress_at: ago(80),
    finished_at: ago(82),
    tokens_in: 80_000,
    tokens_out: 9000,
    cost: null,
    helpers: 0,
  };
  return [
    { ...base, helpers: 3 },
    {
      ...base,
      id: id * 10 + 1,
      kind: "check",
      model: null,
      outcome: "work",
      detail: "The number on page 12 was cut off.",
      started_at: ago(82),
      finished_at: ago(78),
    },
    {
      ...base,
      id: id * 10 + 2,
      state: "running",
      outcome: null,
      started_at: ago(7.4),
      finished_at: null,
      progress: "Writing the test for the page number at the bottom right",
    },
  ];
};

/** A picture the second review of `reviewed` saved. */
const seenBy = (id: number, criterion: string): Attachment => ({
  id,
  name: `review-${id}.png`,
  media_type: "image/png",
  size: 4000,
  hash: `p${id}`,
  created_at: ago(20),
  added_by: "review",
  attempt_id: REVIEW,
  criterion,
  comment_id: null,
});

/** Between the check and the build that runs now: a review that showed nothing, then one with pictures. */
function reviewed([first, check, now]: [Attempt, Attempt, Attempt]): Attempt[] {
  const review: Attempt = { ...first, id: REVIEW - 1, kind: "review", model: "claude-opus-5-6", outcome: "work" };
  return [
    first,
    check,
    { ...review, fingerprint: "pictures:none", started_at: ago(40), finished_at: ago(36) },
    {
      ...review,
      id: REVIEW,
      findings: [{ claim: "The number on the last page sits on top of the text.", proof: "Seen on page 3.", blocking: true, same_as: null, name: null }],
      started_at: ago(24),
      finished_at: ago(20),
    },
    now,
  ];
}

function events(id: number): Event[] {
  const e = (n: number, minutes: number, actor: string, kind: string, payload: Record<string, unknown>): Event => ({
    id: id * 10 + n,
    product_id: 1,
    ticket_id: id,
    kind,
    actor,
    payload,
    at: ago(minutes),
  });
  return [
    e(5, 8, "mandalia", "ticket.moved", { from: "todo", to: "in_progress", resolution: null }),
    e(4, 300, "person", "ticket.edited", {
      changes: [
        { field: "priority", from: "medium", to: "high" },
        { field: "labels", from: [], to: ["saving"] },
      ],
    }),
    e(3, 1500, "person", "question.answered", { question: "Where should the number go?", answer: "At the bottom right" }),
    e(2, 3000, "person", "ticket.linked", { kind: "depends_on", to: 104 }),
    e(1, 26_000, "mandalia", "ticket.created", {}),
  ];
}

const QUESTIONS: Question[] = [
  {
    id: 1,
    product_id: 1,
    ticket_id: 110,
    kind: "choice",
    ask: {
      text: "How should people pick the pages they want to keep?",
      options: [
        { label: "Press the pages to keep", effect: "Every page is shown as a small picture. Easiest to use, slower with very long files." },
        { label: "Type the numbers, such as 1-4, 9", effect: "Quick for long files. People have to know the numbers." },
        { label: "Both", effect: "Takes about a day longer to build." },
      ],
      recommended: 0,
    },
    why: "Both ways work, and the rest of the ticket depends on which one you want.",
    default_at: null,
    answer: null,
    created_at: ago(55),
    product_name: "PDF Binder",
    ticket_key: "PDF-10",
    ticket_title: "Choose which pages to keep from each file",
  },
  {
    id: 2,
    product_id: 2,
    ticket_id: 204,
    kind: "choice",
    ask: {
      text: "Email needs an account to send from. What should happen?",
      options: [
        { label: "Show the result on the page only", effect: "Nothing is sent. No account is needed." },
        { label: "Drop this ticket", effect: "The rest goes on without it." },
        { label: "Show it with a link to the book", effect: "Nothing is sent. The result links to the book’s page on Open Library." },
      ],
      recommended: 0,
      adds: { option: 2, host: "openlibrary.org", purpose: "It finds the page of the book that won." },
    },
    why: "Four ways of sending were tried and each one asked for a password.",
    default_at: null,
    answer: null,
    created_at: ago(140),
    product_name: "Book Club Votes",
    ticket_key: "BOOK-4",
    ticket_title: "Send the result by email",
  },
  {
    id: 3,
    product_id: null,
    ticket_id: null,
    kind: "usage",
    ask: {
      text: "This week’s Claude use is nearly at the part kept for you. Go on?",
      options: [
        { label: "Rest until Monday", effect: "Your 20% stays free." },
        { label: "Use my part as well", effect: "Work goes on. You may not be able to use Claude yourself until Monday." },
      ],
      recommended: 0,
    },
    why: "",
    default_at: new Date(Date.now() + 90 * MINUTE).toISOString(),
    answer: null,
    created_at: ago(10),
    product_name: null,
    ticket_key: null,
    ticket_title: null,
  },
];

export interface World {
  github: GitHub;
  phone: Phone;
  state: State;
  tickets: Ticket[];
  details: Map<string, Pick<TicketDetail, "links" | "comments" | "attachments" | "attempts" | "events"> & { measured?: TicketDetail["measured"] }>;
  releases: Release[];
  /** What a test says of a product beside the rest, by its key: its pages outside mandalia. */
  said: Record<string, Partial<ProductDetail>>;
  /** The keys that are saved, by name. As the engine, nothing answers with one. */
  saved: string[];
  schedules: Schedule[];
  plans: Map<number, PlanDetail>;
  milestones: Milestone[];
  /** Keys of the tickets the person took out of their milestone. */
  leftOut: Set<string>;
  areas: { id: number; product_id: number; name: string; description: string }[];
  views: SavedView[];
  rules: RuleRow[];
  /** The libraries the person said yes to publishing, by key, and whether only the package. */
  publishing: Record<string, boolean>;
  alone: Record<string, boolean>;
  /** The libraries whose own repository became public. */
  whole: Record<string, boolean>;
}

/** What the engine stores of a milestone. */
export type Milestone = Pick<MilestoneRow, "id" | "product_id" | "name" | "description" | "try_it" | "position" | "starts_on" | "due_on" | "finished_at"> & {
  tried_at?: string;
};

const BUILDING = ["in_progress", "in_review", "needs_you"];

/** The counts and the estimate of crates/store/src/milestones.rs. */
export function milestonesOf(world: World, product_id: number): MilestoneRow[] {
  const all = world.tickets.filter((t) => t.product_id === product_id && t.type !== "epic");
  const points = (list: readonly Ticket[]): number => list.reduce((sum, t) => sum + (t.estimate ?? 1), 0);
  const finished = points(all.filter((t) => t.resolution === "done" && Date.parse(t.closed_at ?? "") > Date.now() - 14 * DAY));
  const age = Math.floor((Date.now() - Math.min(...all.map((t) => Date.parse(t.created_at)))) / DAY) + 1;
  const span = Math.min(age, 14);
  let ahead = 0;
  return world.milestones
    .filter((m) => m.product_id === product_id)
    .sort((a, b) => a.position - b.position || a.id - b.id)
    .map((m) => {
      const own = all.filter((t) => t.milestone_id === m.id);
      const done = own.filter((t) => t.resolution === "done");
      const building = own.filter((t) => BUILDING.includes(t.status));
      const waiting = own.filter((t) => t.status === "backlog" || t.status === "todo");
      const left = points(building) + points(waiting);
      ahead += left;
      const begun = done.length > 0 || building.length > 0 || own.some((t) => t.started_at !== null);
      return {
        ...m,
        state: m.finished_at !== null ? "finished" : begun || (m.starts_on !== null && m.starts_on <= date(0)) ? "going_on" : "not_started",
        open: own.filter((t) => t.status !== "done").length,
        done: done.length,
        building: building.length,
        points_done: points(done),
        points_building: points(building),
        points_waiting: points(waiting),
        ready_on: left > 0 && finished > 0 && span >= 5 ? date(Math.ceil((ahead * span) / finished)) : null,
      };
    });
}

/** As the database: a ticket added opens a milestone again, and its last one closed finishes it. */
export function follow(world: World, before: Ticket | null, after: Ticket): void {
  const m = world.milestones.find((x) => x.id === after.milestone_id);
  if (m === undefined || after.type === "epic") return;
  if (after.status !== "done") {
    if (before === null || before.status === "done" || before.milestone_id !== m.id) m.finished_at = null;
  } else if (before !== null && before.status !== "done" && m.finished_at === null) {
    const own = world.tickets.filter((t) => t.milestone_id === m.id && t.type !== "epic");
    if (own.every((t) => t.status === "done") && own.some((t) => t.resolution === "done")) m.finished_at = new Date().toISOString();
  }
}

/** The first product has two finished versions and one planned, the second one of each. */
function versions(): Release[] {
  const version = (id: number, product_id: number, name: string, ago: number | null, description: string, notes: string[]): Release => ({
    id,
    product_id,
    name,
    description,
    notes: notes.join("\n"),
    released_at: ago === null ? null : daysAgo(ago),
    due_on: null,
    tickets: 0,
  });
  return [
    version(6, 1, "0.4.0", null, "", []),
    { ...version(3, 1, "0.3.0", null, "Sorting pages by hand", []), due_on: date(6) },
    version(2, 1, "0.2.0", 3, "", ["Pages can now be turned the right way up.", "A large file no longer stops the page."]),
    version(1, 1, "0.1.0", 7, "The first one to use", ["Two PDFs can be joined into one."]),
    version(5, 2, "0.2.0", null, "Telling everyone who won", []),
    version(4, 2, "0.1.0", 4, "The first vote", ["Members can vote on the next book."]),
  ];
}

export function countProducts(world: World): void {
  world.releases = world.releases.map((r) => ({ ...r, tickets: world.tickets.filter((t) => t.release_id === r.id && t.type !== "epic").length }));
  world.state.products = world.state.products.map((p) => {
    const own = world.tickets.filter((t) => t.product_id === p.id && t.type !== "epic");
    return {
      ...p,
      open: own.filter((t) => t.status !== "done").length,
      done: own.filter((t) => t.resolution === "done").length,
      needs_you: world.state.questions.filter((q) => q.product_id === p.id).length,
      ...(p.itself ? { later: 0 } : {}),
    };
  });
}

function packageOf(world: World, p: ProductCard): ProductDetail["libraries"]["package"] {
  const publish = world.publishing[p.key] ?? false;
  // As the engine: once a version is out, the address stays, also after "Stop publishing". A change of
  // way is carried out at once, and a repository that became public stays so.
  const out = p.key in world.publishing;
  const only = world.alone[p.key] ?? false;
  const own = p.github_url ?? `https://github.com/example/${p.slug}`;
  const url = out ? `${only ? own.replace(/[^/]+$/, "book-club-cards") : own}/releases` : null;
  return { publish, only, open: world.whole[p.key] ?? false, url, newest: "0.2.1", published: out ? "0.2.1" : null, note: null, found: [] };
}

/** The second product looks for what the others keep of their own: one has leftovers, one is clean. */
function librariesOf(world: World, p: ProductCard): ProductDetail["libraries"] {
  const library = world.state.products.find((x) => x.id === 2);
  const users = world.state.products.filter((x) => x.id !== 2);
  const has = (id: number) =>
    id === 1
      ? ({ copy: "newest", version: "0.2.0", numbered: { behind: 0, why: null, ticket: null } } as const)
      : ({ copy: "copy", version: null, numbered: null } as const);
  const leftovers = (id: number) =>
    id === 1 ? { count: 0, failed: false, ticket: null } : { count: 3, failed: false, ticket: `${users.find((x) => x.id === id)?.key}-1` };
  if (p.id === 2)
    return {
      shares: true,
      uses: [],
      used_by: users.map((x) => ({ key: x.key, name: x.name, ...has(x.id) })),
      own: [],
      package: packageOf(world, p),
      packages: [],
      products: users.map((x) => ({
        key: x.key,
        name: x.name,
        ...has(x.id),
        leftovers: leftovers(x.id),
        exceptions: x.id === 1 ? ["src/ui/Cover.tsx: a book cover turns like a page, which no shared part does"] : [],
      })),
    };
  return {
    shares: false,
    uses:
      library === undefined
        ? []
        : [
            {
              slug: library.slug,
              name: library.name,
              key: library.key,
              ...has(p.id),
            },
          ],
    used_by: [],
    own: library === undefined ? [] : [{ library: library.name, leftovers: leftovers(p.id) }],
    products: [],
    package: null,
    packages: [],
  };
}

/** As the engine counts them: groups and dropped tickets are not counted. */
function areasOf(world: World, product: number): AreaRow[] {
  return world.areas
    .filter((a) => a.product_id === product)
    .sort((a, b) => a.name.localeCompare(b.name))
    .map(({ id, name, description }) => {
      const own = world.tickets.filter((t) => t.component_id === id && t.type !== "epic" && (t.resolution ?? "done") === "done");
      const open = own.filter((t) => t.status !== "done");
      const changed_at =
        own
          .map((t) => t.updated_at)
          .sort()
          .at(-1) ?? null;
      return { id, name, description, open: open.length, done: own.length - open.length, bugs: open.filter((t) => t.type === "bug").length, changed_at };
    });
}

/** Book Club Votes: a plain timed job, and two checks that file tickets, one of which stopped. */
function schedules(): Schedule[] {
  const job = {
    product_id: 2,
    timezone: "Europe/Paris",
    enabled: true,
    last_ok: true,
    last_output: "",
    next_run_at: new Date(Date.now() + 4 * DAY).toISOString(),
  };
  const plain = { checks: false, found: null, dropped: 0, note: null, ticket: null, stopped: null };
  return [
    {
      ...job,
      ...plain,
      id: 1,
      name: "Remind everyone to vote",
      cron: "0 9 * * 1",
      command: "remind",
      last_run_at: daysAgo(3),
      last_output: "Reminded 6 people.",
    },
    {
      ...job,
      ...plain,
      id: 2,
      checks: true,
      name: "Look for books without a summary",
      cron: "0 6 * * *",
      command: "summaries",
      last_run_at: daysAgo(1),
      found: 12,
      dropped: 1,
      ticket: "BOOK-9",
    },
    {
      ...job,
      ...plain,
      id: 3,
      checks: true,
      name: "Look for books without a cover",
      cron: "0 7 * * *",
      command: "covers",
      last_run_at: daysAgo(1),
      found: 2,
      ticket: "BOOK-8",
      stopped: "unchanged",
    },
  ];
}

export function productDetail(world: World, key: string): ProductDetail | null {
  const p = world.state.products.find((x) => x.key === key);
  if (p === undefined) return null;
  return {
    product: p,
    plans: [...world.plans.values()].map((d) => d.plan).filter((d) => d.product_id === p.id),
    milestones: milestonesOf(world, p.id),
    components: areasOf(world, p.id),
    releases: world.releases.filter((r) => r.product_id === p.id),
    schedules: world.schedules.filter((x) => x.product_id === p.id),
    events: [],
    version_pages: { download: null, github: {} },
    // The second product is a library that the other two build in.
    libraries: librariesOf(world, p),
    address: `http://${p.slug}.localhost:7700`,
    used_by: p.id === 1 ? ["Book Club Votes"] : [],
    keys: p.sources.flatMap((s) => (s.key === undefined ? [] : [{ ...s.key, saved: world.saved.includes(s.key.name) }])),
    ...world.said[p.key],
  };
}

/** Adds mandalia's own product, for the person the app itself: version 0.15.0 is installed, MDL-1 came with it
 *  and MDL-2 waits for the next. Not there unless a test asks, so that the busy day stays three products. */
export function addItself(world: World): void {
  const own = { id: 9, key: "MDL", slug: "mandalia", name: "mandalia", idea: "Turns an idea into a working product.", version: "0.15.0", itself: true };
  world.state.products.push(product(own));
  const out = { product_id: 9, description: "", notes: "", due_on: null, tickets: 0 };
  world.releases.push({ ...out, id: 91, name: "0.16.0", released_at: null }, { ...out, id: 90, name: "0.15.0", released_at: daysAgo(2) });
  const done = { status: "done" as const, release_id: 90, closed_at: daysAgo(3) };
  world.tickets.push(
    ticket(9, "MDL", { ...done, number: 1, title: "Say which version is installed", plain_summary: "The version is shown beside the name." }),
    ticket(9, "MDL", {
      ...done,
      number: 2,
      title: "A calmer board",
      release_id: 91,
      closed_at: ago(30),
      plain_summary: "The board has more room between its cards.",
    }),
  );
  countProducts(world);
}

/** Makes a product one that is published as a page in Claude. */
export function publishedArtifact(world: World, key: string): void {
  const public_url = "https://claude.ai/code/artifact/11111111-2222-3333-4444-555555555555";
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, kind: "artifact", public_url } : p));
}

export function publishQuestion(p: ProductCard, newPage: boolean): Question {
  return {
    id: 900 + p.id,
    product_id: p.id,
    ticket_id: null,
    kind: newPage ? "publish_new" : "publish",
    ask: {
      text: newPage ? `Publish ${p.name} as a new page?` : `Put ${p.name} on the public internet?`,
      options: [
        {
          label: newPage ? "Publish a new page" : "Publish it",
          effect: "It gets a new address, and links to the old one do not lead to it. Only you can open it until you share it in Claude.",
        },
        { label: "Not now", effect: "Nothing changes." },
      ],
      recommended: 0,
    },
    why: newPage ? "The old page stays in Claude, and mandalia no longer updates it." : "",
    default_at: null,
    answer: null,
    created_at: ago(0),
    product_name: p.name,
    ticket_key: null,
    ticket_title: null,
  };
}

/** As the engine asks when something that looks like a key would be sent. */
export function githubQuestion(p: ProductCard): Question {
  return {
    ...publishQuestion(p, false),
    id: 950 + p.id,
    kind: "github",
    ask: {
      text: `${p.name}: there is a private key in src/config.js, so nothing was sent to GitHub.`,
      options: [
        { label: "Keep it on this computer", effect: "Nothing of this product is sent to GitHub." },
        { label: "It is not a real key, send it", effect: "It is sent. This yes counts for this product and these findings only." },
      ],
      recommended: 0,
    },
    why: "",
  };
}

/** As the engine asks when someone changed something on GitHub. */
export function changesQuestion(p: ProductCard): Question {
  return {
    ...githubQuestion(p),
    ask: {
      text: "Bring the changes from GitHub into the product?",
      options: [
        {
          label: "Bring them in",
          effect: "They are joined with the finished work and checked before the product runs with them. Say yes only if you know where they come from.",
        },
        { label: "Not now", effect: "The product stays as it is, and nothing new is sent to GitHub." },
      ],
      recommended: 1,
    },
    why: "5 changes were made there, by Ann Example and sam-the-builder, in src/pages/Home.tsx, src/words/a-rather-long-name-for-a-file-that-goes-on.ts, README.md and 2 more files.",
  };
}

export function newWorld(): World {
  const tickets = [...PDF.map((t) => ticket(1, "PDF", t)), ...BOOK.map((t) => ticket(2, "BOOK", t))];
  const milestone = (id: number, name: string, from: number, to: number, description: string): Milestone => ({
    id,
    product_id: Math.floor(id / 10),
    name,
    description,
    try_it: "",
    position: id % 10,
    starts_on: date(from),
    due_on: date(to),
    finished_at: null,
  });
  const details: World["details"] = new Map();
  details.set("PDF-8", {
    links: [
      { kind: "depends_on", outgoing: true, key: "PDF-4", title: "Put the files together into one", status: "done" },
      { kind: "depends_on", outgoing: false, key: "PDF-11", title: "Turn pages that lie on their side", status: "todo" },
    ],
    comments: [
      { id: 1, author: "person", body: "Small numbers please, they should not shout.", created_at: ago(290), asked: null, chose: null },
      { id: 2, author: "mandalia", body: "Noted. They will be as large as the smallest text on the page.", created_at: ago(280), asked: null, chose: null },
    ],
    attachments: [
      {
        id: 1,
        name: "example from the office.pdf",
        media_type: "application/pdf",
        size: 482_000,
        hash: "x",
        created_at: ago(300),
        added_by: "person",
        attempt_id: null,
        criterion: null,
        comment_id: null,
      },
      seenBy(2, "The finished file shows 1, 2, 3 at the bottom of its pages."),
      seenBy(3, "The number does not cover anything on the page."),
    ],
    attempts: reviewed(steps(108)),
    events: events(108),
  });
  const world: World = {
    github: { state: "connected", link: null, code: null, account: "wren", places: ["wren"], place: "wren", message: null },
    phone: { state: "connected", link: null, address: "https://mandalia.tail1234.ts.net" },
    state: {
      version: "1.0.0",
      settings: {
        person_name: "Wren",
        colors: "pink-and-cream",
        light: "day",
        typefaces: "averia",
        text_size: "regular",
        still: false,
        reserve_percent: 20,
        tickets_at_once: 0,
        paused: false,
        setup_done: true,
        terms_accepted_at: daysAgo(21),
        use_reserve_until: null,
        hours: {
          zone: "Europe/Berlin",
          tickets: { when: "any", days: [[], [], [], [], [], [], []], lifted_until: null },
          hunts: { when: "never", days: [[], [], [], [], [], [], []], lifted_until: null },
        },
      },
      products: [
        product({
          id: 1,
          key: "PDF",
          old_keys: ["PDFB"],
          slug: "pdf-binder",
          name: "PDF Binder",
          version: "0.2.0",
          later: 3,
          idea: "Put several PDF files together into one",
          github_url: "https://github.com/wren/pdf-binder",
          github_sent_at: ago(38),
        }),
        product({
          id: 2,
          key: "BOOK",
          slug: "book-club-votes",
          name: "Book Club Votes",
          version: "0.1.0",
          idea: "My book club votes on the next book",
          run_state: "stopped",
          github_url: "https://github.com/wren/book-club-votes",
          github_sent_at: daysAgo(2),
          github_note: "Something was changed on GitHub, so mandalia stopped updating it there.",
          sources: [
            { host: "openlibrary.org", purpose: "It finds the author and the cover of a book from its title." },
            {
              host: "hardcover.app",
              purpose: "It knows how readers rate a book.",
              key: { name: "HARDCOVER_API_KEY", from: "It is free: sign up at hardcover.app and copy it from your account’s page." },
            },
            {
              host: "isbndb.com",
              purpose: "It finds the edition from the number on the back.",
              key: { name: "ISBNDB_API_KEY", from: "You get it at isbndb.com after choosing a plan there, which costs money each month." },
            },
          ],
          updated_at: ago(200),
          plan_id: 2,
          plan_state: "draft",
        }),
        product({
          id: 3,
          key: "KTM",
          slug: "new-3",
          name: "Keep track of my plants",
          idea: "Keep track of my plants and tell me which ones need water today",
          run_state: "new",
          github: false,
          main_commit: null,
          released_commit: null,
          created_at: ago(12),
          updated_at: ago(12),
          plan_id: 3,
          plan_state: "interview",
        }),
      ],
      questions: structuredClone(QUESTIONS),
      to_try: [],
      problems: [],
      usage: [
        { name: "five_hour", used: 0.42, resets_at: new Date(Date.now() + 130 * MINUTE).toISOString(), read_at: ago(1) },
        { name: "seven_day", used: 0.71, resets_at: new Date(Date.now() + 3 * DAY).toISOString(), read_at: ago(1) },
      ],
      claude: { signed_in: true, checked: true, ends_at: new Date(Date.now() + 200 * DAY).toISOString() },
      github: { connected: true },
      publishing: null,
      updating: null,
      paused_until: null,
      hours: { tickets: { open: true, next: null, waiting: 0, lifted_until: null }, hunts: { open: false, next: null, waiting: 0, lifted_until: null } },
      takes_turns: null,
      waits_for_memory: false,
      apps_in_the_way: [],
      usual: { plan: 4, build: 11, check: 2, review: 5 },
    },
    tickets,
    details,
    releases: versions(),
    said: {},
    saved: ["HARDCOVER_API_KEY"],
    schedules: schedules(),
    plans: planDetails(ago),
    milestones: [
      {
        ...milestone(11, "Put files together", -17, -1, "Several PDF files become one."),
        try_it: "Drop two files on the page and press Save.",
        finished_at: daysAgo(1.5),
      },
      milestone(12, "Finishing touches", -2, 12, "Page numbers, turned pages and large files."),
      milestone(21, "The first vote", -10, 6, "Members choose the next book."),
      milestone(22, "Every month", 6, 16, "A new vote starts by itself."),
    ],
    leftOut: new Set(),
    areas: [
      { id: 1, product_id: 1, name: "Reading files", description: "Taking in PDF files and showing what is in them." },
      { id: 2, product_id: 1, name: "Saving", description: "Writing the finished file and where it goes." },
      { id: 6, product_id: 1, name: "Pages", description: "The order of the pages, turning them and leaving some out." },
      { id: 3, product_id: 2, name: "Books", description: "" },
      { id: 4, product_id: 2, name: "Voting", description: "" },
      { id: 5, product_id: 2, name: "Results", description: "" },
    ],
    views: [{ id: 1, name: "Urgent for me", query: "priority=high" }],
    publishing: {},
    alone: {},
    whole: {},
    rules: [
      {
        id: 1,
        name: "Fixes come first",
        rule: { trigger: { on: "created" }, only_types: ["bug"], actions: [{ do: "set_priority", priority: "high" }] },
        enabled: true,
      },
    ],
  };
  countProducts(world);
  return world;
}
