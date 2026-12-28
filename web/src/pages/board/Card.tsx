import { Link, Menu, type MenuItem } from "../../../../vendor/petal/ui";
import type { Usual } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { move, moveLast, movesFrom } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { openRow } from "../../parts/openRow.ts";
import { TicketWork } from "../../parts/TicketWork.tsx";
import { day, until } from "../../words/time.ts";
import { CANNOT_START, listed, STATUS } from "../../words/words.ts";
import type { DragControl } from "./useDrag.ts";

interface Props {
  ticket: Ticket;
  usual: Usual;
  address: Address;
  drag: DragControl;
  /** The cards of the column, and which one this is. */
  column: readonly Ticket[];
  at: number;
  /** Something is about to be dropped above this card. */
  mark: boolean;
}

function menuFor(t: Ticket, column: readonly Ticket[], at: number): MenuItem[] {
  const items: MenuItem[] = [];
  const above = column[at - 1];
  const next = column[at + 1];
  const afterNext = column[at + 2];
  if (t.status !== "done") {
    if (above !== undefined) items.push({ name: "Move up", act: () => void move({ ticket: t, to: t.status, before: above.key }) });
    if (next !== undefined)
      items.push({
        name: "Move down",
        act: () => void (afterNext === undefined ? moveLast(t, next) : move({ ticket: t, to: t.status, before: afterNext.key })),
      });
  }
  for (const to of movesFrom(t.status, t.assignee)) if (to !== "done") items.push({ name: `Move to ${STATUS[to]}`, act: () => void move({ ticket: t, to }) });
  if (t.status !== "done") {
    items.push({ name: "It is finished", act: () => void move({ ticket: t, to: "done", resolution: "done" }) });
    items.push({ name: "Drop it", act: () => void move({ ticket: t, to: "done", resolution: "dropped" }) });
  }
  return items;
}

/** Only what a person would act on. Medium priority, for one, says nothing. */
function facts(t: Ticket): string {
  const said = [t.key];
  if (t.status === "done") {
    if (t.resolution !== null && t.resolution !== "done") said.push("dropped");
    else if (t.closed_at !== null) said.push(day(t.closed_at));
    return said.join(", ");
  }
  if (t.priority === "highest" || t.priority === "high") said.push(`${t.priority}\u00a0priority`);
  if (t.assignee === "person") said.push("yours to do");
  if (t.status === "backlog" && t.parked) said.push("set aside");
  if (t.due_on !== null) said.push(`due\u00a0${day(t.due_on)}`);
  return said.join(", ");
}

export function Card({ ticket: t, usual, address, drag, column, at, mark }: Props) {
  const to = withQuery(address, { ticket: t.key });
  const chosen = address.query.get("ticket") === t.key;
  const moving = drag.now.kind === "dragging" && drag.now.ticket.id === t.id;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the title inside is the same link for the keyboard
    <li
      className={`ticket-card${chosen ? " chosen" : ""}${mark ? " mark-above" : ""}${moving ? " moving" : ""}`}
      data-key={t.key}
      draggable
      onDragStart={(event) => {
        event.dataTransfer.setData("text/plain", t.key);
        event.dataTransfer.effectAllowed = "move";
        drag.start(t);
        // Lifted while the browser takes its picture of the card, so that what is carried looks picked up.
        const card = event.currentTarget;
        card.classList.add("lifted");
        setTimeout(() => card.classList.remove("lifted"));
      }}
      onDragEnd={drag.end}
      onClick={openRow(to)}>
      <Link go={go} href={to} className="ticket-card-title" aria-current={chosen ? "page" : undefined}>
        {t.title}
      </Link>
      <p className="small soft">{facts(t)}</p>
      <span className="move-menu">
        <Menu name="Move" label={`Move ${t.key}`} items={menuFor(t, column, at)} />
      </span>
      {t.status !== "done" && t.waits_for.length > 0 && <p className="small stuck">Waits for {listed(t.waits_for)}</p>}
      {t.cannot_start && <p className="small stuck">{CANNOT_START}</p>}
      {t.hold_until !== null && t.working_on === null && (
        <p className="small stuck">
          {t.hold_reason ?? "It rests for now."} Tries again {until(t.hold_until)}.
        </p>
      )}
      <div className="ticket-card-work">
        <TicketWork ticket={t} usual={usual} />
      </div>
    </li>
  );
}
