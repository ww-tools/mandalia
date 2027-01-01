// Stands in for the engine: the calls of docs/api.md over the fixtures, the built page, and a few switches for tests.
import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { extname } from "node:path";
import type { GitHub, Phone, ProductDetail, Renaming, StreamMessage, TicketDetail } from "../../src/api/shapes.ts";
import type { MilestoneRow } from "../../src/api/types/MilestoneRow.ts";
import type { NewTicket } from "../../src/api/types/NewTicket.ts";
import type { Ticket } from "../../src/api/types/Ticket.ts";
import { keeper } from "./files.ts";
import type { Milestone } from "./fixtures.ts";
import {
  addItself,
  ago,
  changesQuestion,
  countProducts,
  follow,
  githubQuestion,
  milestonesOf,
  newWorld,
  productDetail,
  publishedArtifact,
  publishQuestion,
} from "./fixtures.ts";
import { picture } from "./pictures.ts";
import { SCREENS, thinking } from "./plans.ts";
import { history, report } from "./report.ts";

const DIST = new URL("../../dist/", import.meta.url);
const built = keeper();
const KINDS: Record<string, string> = {
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
  ".html": "text/html",
  ".png": "image/png",
  ".webmanifest": "application/manifest+json",
};

/** The engine's own, so that a page it would refuse is refused here too. */
const POLICY =
  "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

type Body = Record<string, unknown>;
/** The files the person sent, by the id of their attachment. */
const sent = new Map<number, { type: string; bytes: Uint8Array }>();
interface Seen {
  method: string;
  path: string;
  body: Body;
}

let world = newWorld();
let seen: Seen[] = [];
let mode: "up" | "down" | "no_session" = "up";
let signIn = { state: "idle", link: null as string | null, message: null };
const streams = new Set<ServerResponse>();
/** Added tickets whose fields are about to be filled in. */
const filling = new Set<NodeJS.Timeout>();
const FILL_AFTER = 2000;

class Refused extends Error {
  readonly status: number;
  readonly code: string;
  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

function tell(topic: StreamMessage["topic"]): void {
  for (const s of streams) s.write(`data: ${JSON.stringify({ topic, product: null, id: null } satisfies StreamMessage)}\n\n`);
}

/** As the engine: a key a product had leads to it, and to its tickets. */
function keyNow(key: string): string {
  return world.state.products.find((p) => p.old_keys.includes(key))?.key ?? key;
}

/** As the engine: the tickets take the new letters, and the old ones go on working. */
function changeKey(key: string, to: string): void {
  if (world.state.products.some((p) => p.key !== key && (p.key === to || p.old_keys.includes(to))))
    throw new Refused(400, "taken", `${to} is or was another product's. ZZ is free.`);
  const id = world.state.products.find((p) => p.key === key)?.id;
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, key: to, old_keys: [...p.old_keys.filter((k) => k !== to), key] } : p));
  const now = (written: string): string => written.replace(new RegExp(`^${key}(?=-)`), to);
  world.tickets = world.tickets.map((t) => (t.product_id === id ? { ...t, key: now(t.key) } : t));
  for (const [ticket, detail] of [...world.details]) {
    world.details.delete(ticket);
    world.details.set(now(ticket), detail);
  }
  world.state.questions = world.state.questions.map((q) => (q.ticket_key === null ? q : { ...q, ticket_key: now(q.ticket_key) }));
  tell("tickets");
  tell("state");
}

function find(written: string): Ticket {
  const key = written.replace(/^\w+(?=-)/, keyNow);
  const t = world.tickets.find((x) => x.key === key) ?? world.tickets.find((x) => x.old_keys.includes(written.toUpperCase()));
  if (t === undefined) throw new Refused(404, "not_found", `There is no ticket ${key}.`);
  return t;
}

function change(key: string, part: Partial<Ticket>): Ticket {
  const before = find(key);
  const next = { ...before, ...part, version: before.version + 1, updated_at: new Date().toISOString() };
  world.tickets = world.tickets.map((t) => (t.key === key ? next : t));
  follow(world, before, next);
  countProducts(world);
  tell("tickets");
  return next;
}

function moveTicket(key: string, b: Body): Ticket {
  const t = find(key);
  const status = b.status as Ticket["status"];
  const done = status === "done";
  let rank = t.rank;
  if (typeof b.before === "string") {
    const next = find(b.before);
    const lower = world.tickets.filter((x) => x.product_id === next.product_id && x.rank < next.rank && x.key !== key).map((x) => x.rank);
    rank = (Math.max(next.rank - 2, ...lower) + next.rank) / 2;
  }
  const resolution = done ? ((b.resolution as Ticket["resolution"] | undefined) ?? (t.assignee === "person" ? "done" : "dropped")) : null;
  return change(key, { status, rank, resolution, closed_at: done ? new Date().toISOString() : null, working_on: status === t.status ? t.working_on : null });
}

/** As the engine: a new number in the other product, and the old one goes on leading to it. */
function changeProduct(key: string, into: string): Ticket {
  const t = find(key);
  const product = world.state.products.find((p) => p.key === into);
  if (product === undefined) throw new Refused(404, "not_found", "There is no such product.");
  if (product.id === t.product_id) return t;
  if (t.working_on !== null || (t.assignee === "claude" && ["in_progress", "in_review", "needs_you"].includes(t.status)))
    throw new Refused(409, "cannot_move", "This ticket is being worked on. Move it back to To do first.");
  const taken = world.tickets.flatMap((x) => [x.key, ...x.old_keys]).filter((k) => k.startsWith(`${into}-`));
  const had = t.old_keys.find((k) => k.startsWith(`${into}-`));
  const number = had === undefined ? Math.max(0, ...taken.map((k) => Number(k.slice(into.length + 1)))) + 1 : Number(had.slice(into.length + 1));
  const next: Ticket = {
    ...t,
    key: `${into}-${number}`,
    number,
    product_id: product.id,
    old_keys: [...t.old_keys.filter((k) => k !== had), t.key].sort(),
    release_id: null,
    milestone_id: null,
    component_id: null,
    parent_id: null,
    merged_commit: null,
    version: t.version + 1,
  };
  const known = detail(t.key);
  world.tickets = world.tickets.map((x) => (x.id === t.id ? next : x));
  const event = {
    id: Date.now(),
    product_id: product.id,
    ticket_id: t.id,
    kind: "ticket.product_changed",
    actor: "person",
    payload: { from: t.key, to: next.key },
    at: new Date().toISOString(),
  };
  world.details.delete(t.key);
  world.details.set(next.key, {
    links: known.links,
    comments: known.comments,
    attachments: known.attachments,
    attempts: known.attempts,
    events: [event, ...known.events],
  });
  follow(world, t, next);
  countProducts(world);
  tell("tickets");
  tell("state");
  return next;
}

function editTicket(key: string, b: Body): Ticket {
  const { version, ...rest } = b;
  if (version !== undefined && version !== find(key).version) throw new Refused(409, "stale", "This ticket changed while you were editing it.");
  const into = world.releases.find((r) => r.id === rest.release_id);
  if (into !== undefined && into.released_at !== null && into.id !== find(key).release_id)
    throw new Refused(409, "version_finished", `${into.name} is out, so it takes no more tickets. A change for it goes into a version to come.`);
  // As the engine: a place of another product is refused, also for a ticket asked for by an old number.
  const product = find(key).product_id;
  const elsewhere = (all: { id: number; product_id: number }[], id: unknown): boolean =>
    typeof id === "number" && all.find((x) => x.id === id)?.product_id !== product;
  if (elsewhere(world.areas, rest.component_id)) throw new Refused(404, "not_found", "That area is gone.");
  if (elsewhere(world.milestones, rest.milestone_id)) throw new Refused(404, "not_found", "That milestone is gone.");
  // What the person takes out stays out.
  if (rest.milestone_id === null) world.leftOut.add(key);
  else if (rest.milestone_id !== undefined) world.leftOut.delete(key);
  const placed = rest.release_id === undefined ? {} : { release_by_person: rest.release_id !== null };
  return change(key, { ...(rest as Partial<Ticket>), ...placed });
}

/** As the engine: an epic has no size, and what is there stays. */
function lacking(t: Ticket): Ticket["lacks"] {
  const there = {
    description: t.body.trim() !== "",
    finished_when: t.criteria.length > 0,
    size: t.estimate !== null || t.type === "epic",
    milestone: t.milestone_id !== null || world.leftOut.has(t.key),
    release: t.release_id !== null,
    area: t.component_id !== null,
    due: t.due_on !== null || t.status === "done",
  };
  return (Object.keys(there) as (keyof typeof there)[]).filter((f) => !there[f]);
}

const neverStarts = (t: Ticket): boolean => t.status === "todo" && t.assignee === "claude" && t.type !== "epic" && t.criteria.length === 0;

/** As the engine does within about a minute: what is empty is filled, without a new version of the ticket. */
function fill(key: string): void {
  const t = find(key);
  const id = t.product_id;
  const open = (): number | undefined => world.releases.findLast((r) => r.product_id === id && r.released_at === null)?.id;
  if (open() === undefined) addRelease(key.split("-")[0] ?? "", "0.1.0");
  if (!world.areas.some((a) => a.product_id === id)) world.areas.push({ id: id * 100, product_id: id, name: "First steps", description: "" });
  let milestone = world.milestones.findLast((m) => m.product_id === id && m.finished_at === null);
  if (milestone === undefined) milestone = addMilestone(id, { name: "The first version" });
  const next: Ticket = {
    ...t,
    body: t.body.trim() === "" ? `${t.title}. It should be easy to find and to understand.` : t.body,
    criteria: t.criteria.length === 0 ? [{ kind: "screen", text: `It can be seen and tried: ${t.title}.`, run: null }] : t.criteria,
    estimate: t.type === "epic" ? null : (t.estimate ?? 2),
    milestone_id: t.milestone_id ?? (world.leftOut.has(key) ? null : milestone.id),
    release_id: t.release_id ?? open() ?? null,
    component_id: t.component_id ?? world.areas.find((a) => a.product_id === id)?.id ?? null,
    due_on: t.due_on ?? new Date(Date.now() + 7 * 86_400_000).toISOString().slice(0, 10),
    lacks: [],
    cannot_start: false,
  };
  world.tickets = world.tickets.map((x) => (x.key === key ? next : x));
  countProducts(world);
  tell("state");
  tell("tickets");
}

function addMilestone(product_id: number, b: Body): Milestone {
  const name = String(b.name ?? "").trim();
  if (name === "") throw new Refused(422, "empty_name", "Give it a name.");
  const own = world.milestones.filter((m) => m.product_id === product_id);
  const made: Milestone = {
    id: Math.max(0, ...world.milestones.map((m) => m.id)) + 1,
    product_id,
    name,
    description: String(b.description ?? ""),
    try_it: "",
    position: Math.max(0, ...own.map((m) => m.position)) + 1,
    starts_on: (b.starts_on as string | undefined) ?? null,
    due_on: (b.due_on as string | undefined) ?? null,
    finished_at: null,
  };
  world.milestones.push(made);
  tell("state");
  return made;
}

/** As the engine: a milestone's open tickets go where the person said. */
function moveOpen(m: Milestone, to: number | null | undefined): void {
  const open = world.tickets.filter((t) => t.milestone_id === m.id && t.status !== "done" && t.type !== "epic");
  if (open.length === 0) return;
  if (to === undefined) throw new Refused(422, "has_open_tickets", `"${m.name}" has open tickets. Say where they go.`);
  for (const t of open) editTicket(t.key, { milestone_id: to });
}

/** As the engine: an area with tickets goes only when they have another one to go to. */
function areaCall(method: string, id: number, b: Body, moveTo: string | null): unknown {
  const area = world.areas.find((a) => a.id === id);
  if (area === undefined) throw new Refused(404, "not_found", "That area is gone.");
  const others = world.areas.filter((a) => a.product_id === area.product_id && a.id !== id);
  if (method === "DELETE") {
    const held = world.tickets.filter((t) => t.component_id === id);
    const to = others.find((a) => String(a.id) === moveTo);
    if (moveTo !== null && to === undefined) throw new Refused(404, "not_found", "Choose another area of this product.");
    if (to === undefined && held.length > 0) throw new Refused(409, "has_tickets", "It has tickets. Say which area they go to.");
    for (const t of held) t.component_id = to?.id ?? null;
    world.areas = world.areas.filter((a) => a.id !== id);
  } else {
    const name = typeof b.name === "string" ? b.name.trim() : null;
    if (name === "") throw new Refused(400, "bad_name", "An area's name has 1 to 60 characters.");
    if (others.some((a) => a.name.toLowerCase() === name?.toLowerCase()))
      throw new Refused(409, "taken", "Another area has this name. To put the two together, join one into the other.");
    Object.assign(area, name === null ? {} : { name }, typeof b.description === "string" ? { description: b.description.trim() } : {});
  }
  tell("tickets");
  tell("state");
  return {};
}

function addArea(product_id: number, name: string): { id: number } {
  const id = Math.max(0, ...world.areas.map((a) => a.id)) + 1;
  world.areas.push({ id, product_id, name, description: "" });
  tell("state");
  return { id };
}

function milestoneCall(method: string, id: number, b: Body, openTo: string | null): unknown {
  const m = world.milestones.find((x) => x.id === id);
  if (m === undefined) throw new Refused(404, "not_found", "That milestone is gone.");
  if (method === "DELETE") {
    moveOpen(m, openTo === null ? undefined : openTo === "none" ? null : Number(openTo));
    for (const t of world.tickets.filter((x) => x.milestone_id === id)) {
      world.leftOut.add(t.key);
      t.milestone_id = null;
    }
    world.milestones = world.milestones.filter((x) => x.id !== id);
  } else {
    const { finished, open_to, tried, ...rest } = b;
    if (tried === true) m.tried_at = new Date().toISOString();
    if (finished === true) moveOpen(m, open_to as number | null | undefined);
    Object.assign(m, rest, finished === undefined ? {} : { finished_at: finished ? new Date().toISOString() : null });
  }
  tell("tickets");
  tell("state");
  return {};
}

/** As the engine: finished with work done, and not tried since. */
function toTry(): MilestoneRow[] {
  return world.state.products
    .flatMap((p) => milestonesOf(world, p.id))
    .filter((m) => {
      const tried = world.milestones.find((x) => x.id === m.id)?.tried_at;
      return m.finished_at !== null && m.done > 0 && (tried === undefined || tried < m.finished_at);
    });
}

function addTicket(b: NewTicket): Ticket {
  const product = world.state.products.find((p) => p.key === b.product);
  if (product === undefined) throw new Refused(404, "not_found", "There is no such product.");
  if (b.title.trim() === "") throw new Refused(422, "no_title", "Say in a few words what should be done.");
  const own = world.tickets.filter((t) => t.product_id === product.id);
  const number = Math.max(0, ...own.map((t) => t.number)) + 1;
  const now = new Date().toISOString();
  const status = b.status ?? "todo";
  const t: Ticket = {
    id: product.id * 100 + number,
    product_id: product.id,
    key: `${product.key}-${number}`,
    number,
    old_keys: [],
    type: b.type ?? "task",
    title: b.title.trim(),
    body: b.body ?? "",
    status,
    resolution: null,
    priority: b.priority ?? "medium",
    assignee: b.assignee ?? "claude",
    reporter: "person",
    estimate: b.estimate ?? null,
    due_on: b.due_on ?? null,
    component_id: b.component_id ?? null,
    milestone_id: b.milestone_id ?? null,
    release_id: b.release_id ?? null,
    release_by_person: b.release_id != null,
    parent_id: b.parent === undefined ? null : find(b.parent).id,
    rank: Math.max(0, ...own.map((x) => x.rank)) + 1,
    labels: b.labels ?? [],
    takes: null,
    // As the engine: something to try from the start, so that no ticket ever says it cannot begin.
    criteria: b.criteria ?? (b.type === "epic" ? [] : [{ kind: "screen", text: b.title.trim(), run: null }]),
    plain_summary: null,
    parked: status === "backlog",
    hold_until: null,
    hold_reason: null,
    merged_commit: null,
    version: 1,
    created_at: now,
    updated_at: now,
    started_at: null,
    closed_at: null,
    waits_for: b.depends_on ?? [],
    cannot_start: false,
    lacks: [],
    working_on: null,
    working_model: null,
    working_since: null,
    progress: null,
  };
  const made = { ...t, lacks: lacking(t), cannot_start: neverStarts(t) };
  world.tickets.push(made);
  follow(world, null, made);
  countProducts(world);
  tell("tickets");
  if (made.lacks.length > 0) {
    const timer = setTimeout(() => {
      filling.delete(timer);
      fill(made.key);
    }, FILL_AFTER);
    filling.add(timer);
  }
  return made;
}

function detail(key: string): TicketDetail {
  const t = find(key);
  const known = world.details.get(t.key) ?? {
    links: [],
    comments: [],
    attachments: [],
    attempts: [],
    events: [{ id: t.id, product_id: t.product_id, ticket_id: t.id, kind: "ticket.created", actor: "mandalia", payload: {}, at: t.created_at }],
  };
  return {
    ticket: t,
    measured: null,
    ...known,
    children: world.tickets.filter((x) => x.parent_id === t.id),
    question: world.state.questions.find((q) => q.ticket_key === t.key) ?? null,
  };
}

function listTickets(q: URLSearchParams): Ticket[] {
  const among = (name: string, value: string): boolean => (q.get(name) ?? value).split(",").includes(value);
  const product = q.get("product");
  if (product !== null) q.set("product", keyNow(product));
  const words = (q.get("q") ?? "").toLowerCase();
  return world.tickets
    .filter(
      (t) =>
        among("product", t.key.split("-")[0] ?? "") &&
        among("status", t.status) &&
        among("type", t.type) &&
        among("priority", t.priority) &&
        among("assignee", t.assignee),
    )
    .filter((t) => !q.has("milestone") || String(t.milestone_id) === q.get("milestone"))
    .filter((t) => !q.has("release") || String(t.release_id) === q.get("release"))
    .filter((t) => !q.has("area") || String(t.component_id) === q.get("area"))
    .filter((t) => `${t.key} ${t.title} ${t.body}`.toLowerCase().includes(words))
    .sort((a, b) => a.rank - b.rank || a.id - b.id);
}

/** As the engine: a site that is there already gets the new purpose. */
function addSource(key: string, host: string, purpose: string): void {
  world.state.products = world.state.products.map((p) =>
    p.key === key ? { ...p, sources: [...p.sources.filter((x) => x.host !== host), { host, purpose }] } : p,
  );
}

function switchInternetOn(key: string): void {
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, internet: true } : p));
}

/** The rule of crates/domain/src/sources.rs. */
const SITE =
  /^(?=.{1,253}$)(?:(?!-)[a-z0-9-]{1,63}(?<!-)\.)+(?!(?:local|localhost|localdomain|internal|intranet|lan|home|corp|private|arpa|test|invalid|example|onion|alt)$)(?=[a-z])(?!-)[a-z0-9-]{2,63}(?<!-)$/;

function sourceCall(method: string, key: string, last: string, b: Body): unknown {
  if (method === "DELETE") {
    const gone = decodeURIComponent(last);
    world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, sources: p.sources.filter((x) => x.host !== gone) } : p));
  } else {
    const typed = String(b.host ?? "");
    const host = typed.trim().toLowerCase();
    const purpose = String(b.purpose ?? "").trim();
    if (!SITE.test(host))
      throw new Refused(
        422,
        "bad_source",
        `"${typed.slice(0, 80)}" is not a site's name. Write only the name, in small letters, such as example.com: no https://, no slash, no port and no address in numbers.`,
      );
    if (purpose === "") throw new Refused(422, "bad_source", "Say in one sentence what the site is for.");
    addSource(key, host, purpose);
  }
  tell("state");
  return world.state.products.find((p) => p.key === key);
}

/** As the engine: the answer says nothing of the key, and it is kept nowhere here. */
function keyCall(method: string, key: string, name: string, b: Body): unknown {
  const asked = world.state.products.find((p) => p.key === key)?.sources.some((s) => s.key?.name === name);
  if (!asked) throw new Refused(422, "not_found", "This product asks for no key of that name.");
  if (method === "POST") {
    const value = String(b.value ?? "");
    if (/[\n\r\0]/.test(value)) throw new Refused(422, "bad_secret", "A key is one line. Copy only the key itself.");
    if (value.trim() === "") throw new Refused(422, "bad_secret", "Paste the key first.");
    if (new TextEncoder().encode(value.trim()).length > 4000) throw new Refused(422, "bad_secret", "That is too long to be a key.");
  }
  world.saved = [...world.saved.filter((n) => n !== name), ...(method === "POST" ? [name] : [])];
  tell("state");
  return {};
}

function planCall(id: number, what: string, b: Body): unknown {
  const p = world.plans.get(id);
  if (p === undefined) throw new Refused(404, "not_found", "That plan is gone.");
  if (what === "") return p;
  if (what === "answers") {
    p.items = p.items.map((i) => (i.id === b.item ? { ...i, answer: String(b.answer) } : i));
    if (p.items.every((i) => i.answer !== null)) p.attempts = thinking(ago, id, p.plan.product_id);
  }
  if (what === "changes") p.plan = { ...p.plan, state: "planning", notes: [...p.plan.notes, String(b.note)] };
  if (what === "approve") {
    p.plan = { ...p.plan, state: "ticketing" };
    const key = world.state.products.find((x) => x.id === p.plan.product_id)?.key ?? "";
    for (const site of p.plan.document?.sources ?? []) addSource(key, site.host, site.purpose);
    if (p.plan.document?.sources.length) switchInternetOn(key);
  }
  if (p.plan.state === "planning" || p.plan.state === "ticketing") p.attempts = thinking(ago, id, p.plan.product_id);
  world.state.products = world.state.products.map((x) => (x.plan_id === id ? { ...x, plan_state: p.plan.state } : x));
  tell("plan");
  return what === "approve" ? world.state.products.find((x) => x.id === p.plan.product_id) : {};
}

/** As the engine: words and files are kept together, as a comment unless they are only added under Files. */
async function keep(key: string, b: Body, about: { asked: string | null; chose: string | null } | null): Promise<void> {
  const known = detail(key);
  const words = String(b.words ?? b.body ?? "").trim();
  const files = (b.files as File[] | undefined) ?? [];
  const at = new Date().toISOString();
  const comment = about === null ? null : Date.now();
  const attachments = [];
  for (const [n, file] of files.entries()) {
    const id = Date.now() + n + 1;
    sent.set(id, { type: file.type, bytes: new Uint8Array(await file.arrayBuffer()) });
    attachments.push({
      id,
      name: file.name,
      media_type: file.type,
      size: file.size,
      hash: `h${id}`,
      created_at: at,
      added_by: "person",
      attempt_id: null,
      criterion: null,
      comment_id: comment,
    });
  }
  const { links, comments, attempts, events, attachments: before } = known;
  world.details.set(key, {
    links,
    attempts,
    events,
    comments: comment === null || about === null ? comments : [...comments, { id: comment, author: "person", body: words, created_at: at, ...about }],
    attachments: [...before, ...attachments],
  });
  tell("tickets");
}

/** As the engine: only a choice says yes to anything; words and files need a ticket. */
async function answerQuestion(id: number, b: Body): Promise<void> {
  const asked = world.state.questions.find((q) => q.id === id);
  if (asked === undefined) return;
  const chose = typeof b.option === "number" ? (asked.ask.options[b.option]?.label ?? null) : null;
  const own = String(b.words ?? "").trim() !== "" || ((b.files as File[] | undefined) ?? []).length > 0;
  if (own && asked.ticket_key === null) throw new Refused(400, "choose", "This question is answered with one of its buttons.");
  if (own && asked.ticket_key !== null) {
    await keep(asked.ticket_key, b, { asked: asked.ask.text, chose });
    if (find(asked.ticket_key).status === "needs_you") change(asked.ticket_key, { status: "todo" });
  }
  const adds = asked.ask.adds;
  const key = world.state.products.find((p) => p.id === asked.product_id)?.key;
  if (adds !== undefined && adds.option === b.option && key !== undefined) {
    addSource(key, adds.host, adds.purpose);
    switchInternetOn(key);
  }
  world.state.questions = world.state.questions.filter((q) => q.id !== id);
  countProducts(world);
  tell("state");
}

async function ticketCall(method: string, written: string, what: string, b: Body): Promise<unknown> {
  const key = find(written).key;
  if (method === "GET") return detail(key);
  if (method === "PATCH") return editTicket(key, b);
  if (what === "move") return moveTicket(key, b);
  if (what === "product") return changeProduct(key, String(b.product));
  if (what === "comments") await keep(key, b, { asked: null, chose: null });
  if (what === "attachments") await keep(key, b, null);
  if (what === "answer") {
    await keep(key, b, { asked: null, chose: null });
    change(key, { status: "todo" });
  }
  if (what === "undo") return { ...find(key), key: "PDF-18" };
  tell("tickets");
  return {};
}

/** As the engine: a new page and a first publishing are asked about first. */
function publish(key: string, newPage: boolean): void {
  const p = world.state.products.find((x) => x.key === key);
  if (p === undefined || (p.public_url !== null && !newPage)) return;
  world.state.questions = [...world.state.questions, publishQuestion(p, newPage)];
  countProducts(world);
  tell("state");
}

/** Looking, installing and putting away the line about it. A test moves the steps on through /test/state. */
function update(method: string): unknown {
  if (method === "GET") return { current: "1.0.0", latest: "1.1.0", notes: "Plans are written faster.", trouble: null };
  world.state.updating = method === "POST" ? { state: "downloading", version: "1.1.0", since: new Date().toISOString(), backup: null, message: null } : null;
  tell("state");
  return {};
}

function keepOnGitHub(key: string, github: boolean): void {
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, github } : p));
  tell("state");
}

function madePublic(key: string, github_public: boolean): void {
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, github_public } : p));
  tell("state");
}

function askAboutKey(key: string): void {
  const p = world.state.products.find((x) => x.key === key);
  if (p === undefined) return;
  world.state.questions = [...world.state.questions, githubQuestion(p)];
  countProducts(world);
  tell("state");
}

/** Someone changed something there; after "Not now" only the note is left. */
function changedOnGitHub(key: string, note: string, ask: boolean): void {
  world.state.products = world.state.products.map((p) => (p.key === key ? { ...p, github_note: note } : p));
  const p = world.state.products.find((x) => x.key === key);
  if (p === undefined) return;
  if (ask) world.state.questions = [changesQuestion(p), ...world.state.questions];
  countProducts(world);
  tell("state");
}

function setGitHub(part: Partial<GitHub>): void {
  world.github = { state: "idle", link: null, code: null, account: null, places: [], place: null, message: null, ...part };
  world.state.github = { connected: world.github.state === "connected" };
  tell("state");
}

/** As the engine: every change answers {} and the page asks again. */
function github(method: string, id: string, b: Body): unknown {
  if (method === "GET") return world.github;
  if (id === "connect") setGitHub({ state: "waiting", link: "https://github.com/login/device", code: "ABCD-1234" });
  else if (id === "place") setGitHub({ ...world.github, state: "connected", place: String(b.place) });
  else if (world.github.state === "waiting") setGitHub({});
  else
    setGitHub({
      message: "Disconnected. Your repositories on GitHub stay as they are. You can also remove “GitHub CLI” at https://github.com/settings/applications.",
    });
  return {};
}

/** As the engine: connecting begins with Tailscale's sign-in; a test moves it on through /test/phone. */
function setPhone(part: Partial<Phone>): void {
  world.phone = { state: "off", link: null, address: null, ...part };
  tell("state");
}

function phone(method: string): unknown {
  if (method === "GET") return world.phone;
  setPhone(method === "POST" ? { state: "sign_in", link: "https://login.tailscale.com/a/0123456789" } : {});
  return {};
}

/** The rules of crates/store/src/versions.rs that the pages meet. */
function addRelease(key: string, name: string): unknown {
  const product_id = world.state.products.find((p) => p.key === key)?.id ?? 0;
  if (!/^\d+\.\d+\.\d+$/.test(name)) throw new Refused(422, "bad_version", "A version is a number, such as 0.2.0.");
  const id = Math.max(0, ...world.releases.map((r) => r.id)) + 1;
  world.releases.unshift({ id, product_id, name, description: "", notes: "", released_at: null, due_on: null, tickets: 0 });
  tell("state");
  return { id };
}

function releaseCall(method: string, id: number, b: Body): unknown {
  const version = world.releases.find((r) => r.id === id);
  if (version === undefined) throw new Refused(404, "not_found", "That version is gone.");
  if (method === "DELETE") {
    if (version.released_at !== null) throw new Refused(409, "version_finished", `${version.name} is out, so it stays.`);
    if (version.tickets > 0) throw new Refused(409, "version_in_use", `${version.name} still has tickets. Move them to another version first.`);
    world.releases = world.releases.filter((r) => r.id !== id);
  } else Object.assign(version, b);
  tell("state");
  return {};
}

/** As the engine: one that is not named goes to the end. */
function orderProducts(ids: number[]): unknown {
  const at = (id: number) => (ids.includes(id) ? ids.indexOf(id) : ids.length);
  world.state.products = [...world.state.products].sort((a, b) => at(a.id) - at(b.id));
  tell("state");
  return {};
}

const plain = (name: string): string =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "");

/** As the engine: the answer says nothing of what is left; the page asks again. */
/** As the engine: the address follows the name, when no other product has or had that one. */
function renaming(key: string, name: string): Renaming {
  const p = world.state.products.find((one) => one.key === key);
  if (p === undefined) throw new Refused(404, "not_found", "There is no such product.");
  const fit = plain(name);
  const taken = world.state.products.some((one) => one !== p && (one.slug === fit || one.old_slugs.includes(fit)));
  const address = taken ? p.slug : fit;
  // Its name on GitHub is mandalia's when it is the one the product's present name asks for.
  const ours = p.github && p.github_url?.split("/").pop() === plain(p.name);
  const repository = ours && fit !== plain(p.name) ? fit : null;
  return { address, taken: taken ? fit : null, browser: p.id === 1, folder: [p.folder ?? p.slug, p.folder_note === null], repository };
}

function rename(key: string, name: string): void {
  const will = renaming(key, name);
  world.state.products = world.state.products.map((p) => {
    if (p.key !== key) return p;
    if (will.address === p.slug) return { ...p, name };
    const [folder = p.slug, free] = will.folder ?? [];
    const old_slugs = [...p.old_slugs.filter((s) => s !== will.address), p.slug];
    return { ...p, name, slug: will.address, old_slugs, folder: free ? null : folder };
  });
  tell("state");
}

function removeProduct(key: string): unknown {
  world.state.products = world.state.products.filter((p) => p.key !== key);
  tell("state");
  return {};
}

async function answer(method: string, url: URL, b: Body): Promise<unknown> {
  const [, , , area = "", given = "", what = "", last = ""] = url.pathname.split("/");
  let id = given;
  const { state } = world;
  switch (area) {
    case "state":
      return { ...state, to_try: toTry() };
    case "github":
      return github(method, id, b);
    case "phone":
      return phone(method);
    case "settings":
      state.settings = { ...state.settings, ...b };
      tell("state");
      return state.settings;
    // As the engine: "Work now" holds until the next chosen hour, which a test sets as `next`.
    case "hours": {
      const line = state.hours[id as "tickets" | "hunts"];
      const lifted_until = method === "POST" ? (line.next ?? new Date(Date.now() + 3650 * 86_400_000).toISOString()) : null;
      state.hours = { ...state.hours, [id]: { ...line, open: method === "POST", lifted_until } };
      tell("state");
      return {};
    }
    case "pause":
    case "resume":
      state.settings = { ...state.settings, paused: area === "pause" };
      return {};
    case "products":
      if (id === "order") return orderProducts(b.ids as number[]);
      id = keyNow(id);
      if (method === "PATCH" && typeof b.key === "string") {
        changeKey(id, b.key);
        return state.products.find((p) => p.key === b.key);
      }
      if (what === "rename") return renaming(id, url.searchParams.get("name") ?? "");
      if (method === "PATCH" && typeof b.name === "string") rename(id, b.name);
      if (what === "sources") return sourceCall(method, id, last, b);
      if (what === "keys") return keyCall(method, id, last, b);
      if (what === "releases") return addRelease(id, String(b.name));
      if (what === "components") return addArea(state.products.find((p) => p.key === id)?.id ?? 0, String(b.name));
      if (what === "milestones" && last === "order") {
        for (const [at, one] of (b.ids as number[]).entries()) Object.assign(world.milestones.find((m) => m.id === one) ?? {}, { position: at + 1 });
        tell("state");
        return {};
      }
      if (what === "milestones") return { id: addMilestone(state.products.find((p) => p.key === id)?.id ?? 0, b).id };
      if (method === "GET") {
        const found = productDetail(world, id);
        if (found === null) throw new Refused(404, "not_found", "There is no such product.");
        return found;
      }
      if (method === "DELETE" && what === "") return removeProduct(id);
      if (what === "start" || what === "stop")
        state.products = state.products.map((p) => (p.key === id ? { ...p, run_state: what === "start" ? "running" : "stopped" } : p));
      if (what === "plans") return { id: 3 };
      if (what === "publish") publish(id, b.new_page === true);
      if (method === "PATCH" && typeof b.github === "boolean") keepOnGitHub(id, b.github);
      if (method === "PATCH" && typeof b.hunts_itself === "boolean")
        state.products = state.products.map((p) => (p.key === id ? { ...p, hunts_itself: b.hunts_itself as boolean } : p));
      if (method === "PATCH" && typeof b.publish_package === "boolean") world.publishing[id] = b.publish_package;
      if (method === "PATCH" && b.publish_package === true) world.alone[id] = b.package_only === true;
      if (method === "PATCH" && b.publish_package === true && b.package_only !== true) {
        world.whole[id] = true;
        madePublic(id, true);
      }
      // As the engine: what is said to be fine leaves the list, and the note goes with the last one.
      if (method === "PATCH" && Array.isArray(b.package_fine)) {
        const libraries = world.said[id]?.libraries;
        const pack = libraries?.package;
        const fine = b.package_fine as string[];
        if (libraries && pack) {
          const found = pack.found.filter((find) => !find.ids.some((one) => fine.includes(one)));
          libraries.package = { ...pack, found, note: found.length > 0 ? pack.note : null };
          tell("state");
        }
      }
      if (what === "stop") return { used_by: productDetail(world, id)?.used_by ?? [] };
      return id === "" ? state.products[2] : state.products.find((p) => p.key === id);
    case "schedules":
      // As the engine: switching one on also starts a check again that stopped.
      for (const x of world.schedules.filter((x) => x.id === Number(id))) Object.assign(x, { enabled: b.enabled, stopped: b.enabled ? null : x.stopped });
      tell("state");
      return {};
    case "components":
      return areaCall(method, Number(id), b, url.searchParams.get("move_to"));
    case "milestones":
      return milestoneCall(method, Number(id), b, url.searchParams.get("open_to"));
    case "releases":
      return releaseCall(method, Number(id), b);
    case "plans":
      return planCall(Number(id), what === "screens" ? "" : what, b);
    case "tickets":
      if (id === "bulk") {
        const failed: { ticket: string; message: string }[] = [];
        for (const key of b.tickets as string[]) {
          try {
            if (b.edit !== undefined) editTicket(key, b.edit as Body);
            if (b.move !== undefined) moveTicket(key, { status: b.move });
          } catch (error) {
            if (!(error instanceof Refused)) throw error;
            failed.push({ ticket: key, message: error.message });
          }
        }
        return { failed };
      }
      if (id !== "") return ticketCall(method, id, what, b);
      return method === "GET" ? listTickets(url.searchParams) : addTicket(b as unknown as NewTicket);
    case "questions":
      await answerQuestion(Number(id), b);
      return {};
    case "reports":
      return report(
        world,
        state.products.find((p) => p.key === keyNow(url.searchParams.get("product") ?? ""))?.id ?? null,
        Number(url.searchParams.get("milestone")),
        Number(url.searchParams.get("days") ?? 30),
      );
    case "views":
      if (method === "POST") world.views.push({ id: Date.now(), name: String(b.name), query: String(b.query) });
      return world.views;
    case "rules":
      return world.rules;
    case "claude":
      if (id === "terms") state.settings = { ...state.settings, terms_accepted_at: new Date().toISOString() };
      if (id === "sign-in" && method === "POST") signIn = { state: "waiting_for_code", link: "https://claude.ai/oauth/authorize", message: null };
      if (what === "code") {
        signIn = { state: "done", link: null, message: null };
        state.claude = { ...state.claude, signed_in: true };
      }
      return method === "GET" ? signIn : {};
    case "backups":
      return [2, 26, 50].map((h) => ({ file: `mandalia-${h}.dump`, size: 4_200_000 + h * 1000, at: ago(h * 60) }));
    case "backup":
      return { file: "mandalia-now.dump" };
    case "update":
      return update(method);
    default:
      throw new Refused(404, "not_found", `${area} ${last} is not here.`);
  }
}

/** Stands in for the drawing the engine makes: a petal and the first letter. */
function mark(key: string): string {
  const name = world.state.products.find((p) => p.key === key)?.name ?? key;
  const [fill, ink] = [...name].reduce((n, c) => n + c.charCodeAt(0), 0) % 2 === 0 ? ["#f3a3ba", "#2c0f1a"] : ["#2a556b", "#fffaf4"]; // design: a drawing of its own, which no page style reaches
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="${fill}" d="M32 63C13 55 2 40 3 23C4 9 13 2 22 6C26 0 38 0 42 6C51 2 60 9 61 23C62 40 51 55 32 63Z"/><text x="32" y="42" text-anchor="middle" font-family="sans-serif" font-weight="700" font-size="32" fill="${ink}">${name[0]}</text></svg>`; // design: a drawing of its own, which no page style reaches
}

async function bodyOf(request: IncomingMessage): Promise<Body> {
  const parts: Buffer[] = [];
  for await (const part of request) parts.push(part as Buffer);
  const type = request.headers["content-type"] ?? "";
  if (type.startsWith("multipart/")) {
    const form = await new Response(Buffer.concat(parts), { headers: { "content-type": type } }).formData();
    const option = form.get("option");
    return { words: form.get("words") ?? "", ...(option === null ? {} : { option: Number(option) }), files: form.getAll("file") };
  }
  const text = Buffer.concat(parts).toString();
  return text.startsWith("{") ? (JSON.parse(text) as Body) : {};
}

function json(response: ServerResponse, status: number, value: unknown): void {
  response.writeHead(status, { "Content-Type": "application/json" }).end(JSON.stringify(value ?? {}));
}

function test(what: string, b: Body): unknown {
  if (what === "reset") {
    for (const timer of filling) clearTimeout(timer);
    filling.clear();
    world = newWorld();
    seen = [];
    sent.clear();
    mode = "up";
    signIn = { state: "idle", link: null, message: null };
    tell("state");
  }
  if (what === "mode") {
    mode = b.mode as typeof mode;
    if (mode !== "up") for (const s of streams) s.destroy();
  }
  if (what === "state") {
    world.state = { ...world.state, ...b, settings: { ...world.state.settings, ...(b.settings as Body | undefined) } };
    tell("state");
  }
  if (what === "github") setGitHub(b as Partial<GitHub>);
  if (what === "phone") setPhone(b as Partial<Phone>);
  if (what === "github-question") askAboutKey(String(b.key));
  if (what === "github-public") madePublic(String(b.key), b.public === true);
  if (what === "github-changes") changedOnGitHub(String(b.key), String(b.note), b.ask === true);
  // For the reports: a product whose work is as old as said.
  if (what === "history") history(world, String(b.key), Number(b.days), Number(b.more ?? 0));
  if (what === "artifact") publishedArtifact(world, String(b.key));
  if (what === "ticket") change(String(b.key), b.part as Partial<Ticket>);
  // What the builder of a performance hunt's ticket measured.
  if (what === "measured") {
    const { links, comments, attachments, attempts, events } = detail(String(b.key));
    world.details.set(String(b.key), { links, comments, attachments, attempts, events, measured: b.measured as TicketDetail["measured"] });
  }
  if (what === "itself") {
    addItself(world);
    tell("state");
  }
  if (what === "detail") world.said[String(b.key)] = b.part as Partial<ProductDetail>;
  return what === "seen" ? seen : {};
}

createServer((request, response) => {
  void (async () => {
    const url = new URL(request.url ?? "/", "http://localhost");
    const method = request.method ?? "GET";
    const body = await bodyOf(request);
    if (url.pathname.startsWith("/test/")) return json(response, 200, test(url.pathname.slice(6), body));
    if (!url.pathname.startsWith("/api/")) {
      const asset = extname(url.pathname);
      const bytes = await built(new URL(asset === "" ? "index.html" : url.pathname.slice(1), DIST)).catch((error: NodeJS.ErrnoException) => {
        if (error.code !== "ENOENT") throw error;
        return null;
      });
      // A file the build names and did not write, such as a font a theme lacks: the test of it says which.
      if (bytes === null) return response.writeHead(404).end();
      response.writeHead(200, { "Content-Type": KINDS[asset] ?? "text/html", "Content-Security-Policy": POLICY });
      return response.end(bytes);
    }
    if (mode === "down") return request.socket.destroy();
    if (mode === "no_session") return json(response, 401, { code: "no_session", message: "Open mandalia from its shortcut.", fix: "" });
    if (url.pathname.endsWith("/stream")) {
      response.writeHead(200, { "Content-Type": "text/event-stream", "Cache-Control": "no-cache" }).write(":\n\n");
      streams.add(response);
      return response.on("close", () => streams.delete(response));
    }
    if (url.pathname.includes("/screens/")) return response.writeHead(200, { "Content-Type": "text/html" }).end(SCREENS[url.pathname.split("/").at(-1) ?? ""]);
    const marked = /\/products\/([^/]+)\/icon$/.exec(url.pathname)?.[1];
    if (marked !== undefined) return response.writeHead(200, { "Content-Type": "image/svg+xml" }).end(mark(marked));
    const file = method === "GET" ? sent.get(Number(/\/attachments\/(\d+)$/.exec(url.pathname)?.[1])) : undefined;
    if (file !== undefined) return response.writeHead(200, { "Content-Type": file.type, "Content-Security-Policy": POLICY }).end(file.bytes);
    const image = method === "GET" ? picture(url.pathname) : null;
    if (image !== null)
      return response.writeHead(200, { "Content-Type": "image/png", "Content-Disposition": "inline", "Content-Security-Policy": POLICY }).end(image);
    if (url.pathname.endsWith("/log"))
      return response.writeHead(200, { "Content-Type": "text/plain" }).end("Reading the ticket\nRunning the tests\n52 passed\n");
    if (method !== "GET") seen.push({ method, path: url.pathname.replace("/api/v1", ""), body });
    try {
      json(response, 200, await answer(method, url, body));
    } catch (error) {
      if (!(error instanceof Refused)) throw error;
      json(response, error.status, { code: error.code, message: error.message, fix: "" });
    }
  })();
}).listen(Number(process.env.PORT ?? 7799));
