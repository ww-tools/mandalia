import type { Event } from "../api/types/Event.ts";
import { day } from "./time.ts";
import { isKey, LINK_OUT, listed, PRIORITY, RESOLUTION, STATUS, TYPE, WHO } from "./words.ts";

const FIELD: Record<string, string> = {
  title: "the title",
  body: "the description",
  type: "the kind",
  priority: "the priority",
  assignee: "who does it",
  labels: "the labels",
  criteria: "what counts as done",
  estimate: "the size",
  due_on: "the due date",
  component_id: "the area",
  milestone_id: "the milestone",
  release_id: "the version",
  parent_id: "the group it belongs to",
};

export function actorName(actor: string): string {
  if (actor === "person" || actor === "you") return "You";
  if (actor === "rule") return "A rule";
  if (actor === "check") return "Its own check";
  return actor === "claude" ? "Claude" : actor;
}

function get(value: unknown, name: string): unknown {
  return typeof value === "object" && value !== null ? Reflect.get(value, name) : undefined;
}

function str(value: unknown): string {
  return typeof value === "string" ? value : "";
}

function shown(field: string, value: unknown): string | null {
  if (value === null || value === undefined || value === "") return "nothing";
  if (typeof value === "number") return field === "estimate" ? String(value) : null;
  if (typeof value !== "string") return null;
  if (field === "priority" && isKey(PRIORITY, value)) return PRIORITY[value].toLowerCase();
  if (field === "type" && isKey(TYPE, value)) return TYPE[value].toLowerCase();
  if (field === "assignee" && isKey(WHO, value)) return WHO[value];
  if (field === "due_on") return day(value);
  return field === "title" ? `“${value}”` : null;
}

function change(c: unknown): string {
  const field = str(get(c, "field"));
  const name = FIELD[field] ?? field.replaceAll("_", " ");
  const to = shown(field, get(c, "to"));
  return to === null ? name : `${name} to ${to}`;
}

/** What happened, as one sentence. Kinds the page does not know yet are still readable. */
export function sentence(e: Event): string {
  const who = actorName(e.actor);
  const p = e.payload;
  switch (e.kind) {
    case "ticket.created": {
      const undoes = str(p.undoes);
      return undoes === "" ? `${who} added this ticket.` : `${who} asked for ${undoes} to be undone.`;
    }
    case "ticket.edited": {
      const changes = Array.isArray(p.changes) ? p.changes.map(change) : [];
      return `${who} changed ${changes.length > 0 ? listed(changes) : "this ticket"}.`;
    }
    case "ticket.moved": {
      const to = str(p.to);
      const how = str(p.resolution);
      if (to === "done" && isKey(RESOLUTION, how)) return how === "done" ? `${who} finished it.` : `${who} closed it: ${RESOLUTION[how].toLowerCase()}.`;
      return `${who} moved it to ${isKey(STATUS, to) ? STATUS[to] : to}.`;
    }
    case "ticket.linked": {
      const kind = str(p.kind);
      return `${who} linked it to another ticket${isKey(LINK_OUT, kind) ? ` (${LINK_OUT[kind].toLowerCase()})` : ""}.`;
    }
    case "ticket.merged":
      return "The change went into the product.";
    case "ticket.rewritten":
      return "The description was rewritten to make it clearer.";
    case "ticket.overdue":
      return "The due date passed.";
    case "question.answered":
      return `${who} answered “${str(p.question)}” ${str(p.answer) === "" ? "in their own words" : `with “${str(p.answer)}”`}.`;
    case "ticket.product_changed":
      return `${who} moved it to another product: ${str(p.from)} is now ${str(p.to)}.`;
    case "product.key_changed":
      return `${who} changed the letters on its tickets from ${str(p.from)} to ${str(p.to)}.`;
    case "product.created":
      return `${who} asked for this product.`;
    case "product.hunt_asked":
      return `${who} started a performance hunt.`;
    case "product.hunted":
      return `A round of the performance hunt finished. New tickets: ${Number(p.filed)}.`;
    case "product.hunt_round":
      return `Round ${Number(p.round)} of the performance hunt is next.`;
    case "product.hunt_stopped":
      return `${who} stopped the performance hunt. It starts no new round.`;
    case "product.hunt_over":
      return str(p.said);
    case "product.crashed":
      return "It stopped by itself.";
    case "product.main_fails":
      return "A check failed on the product itself, so a ticket to repair it was added.";
    case "plan.approved":
      return `${who} approved the plan.`;
    default:
      return `${who}: ${e.kind.replace(/^\w+\./, "").replaceAll("_", " ")}.`;
  }
}
