import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { MilestoneState } from "../../api/types/MilestoneState.ts";
import { DAY, day, dayOf } from "../../words/time.ts";
import { count, type Words } from "../../words/words.ts";

export const MILESTONE: Words<MilestoneState> = { not_started: "Not started", going_on: "Going on", finished: "Finished" };

export interface Outlook {
  /** Its last day has passed and it is not done. */
  overdue: string | null;
  lines: { text: string; behind: boolean }[];
}

/** The days left or how late it is, and whether it will be ready in time, said as an estimate. */
export function outlook(m: MilestoneRow, now = new Date()): Outlook {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const left = m.due_on === null ? null : Math.round((dayOf(m.due_on).getTime() - today) / DAY);
  const unfinished = m.open > 0 || m.done === 0;
  const due = m.due_on === null ? "" : day(m.due_on);
  const overdue = left !== null && left < 0 && unfinished ? `${count(-left, "day")} late` : null;
  const lines: Outlook["lines"] = [];
  if (left === null) lines.push({ text: "No last day", behind: false });
  else if (left > 0) lines.push({ text: `${count(left, "day")} left, due ${due}`, behind: false });
  else lines.push({ text: left === 0 ? "Due today" : `Was due ${due}`, behind: false });
  if (m.open + m.done === 0) lines.push({ text: "No tickets yet", behind: false });
  else if (m.open === 0) lines.push({ text: "All its tickets are finished", behind: false });
  else if (m.ready_on === null) lines.push({ text: "No estimate yet, too little was finished lately", behind: false });
  else {
    const about = `ready about ${day(m.ready_on)}`;
    const late = m.due_on !== null && m.ready_on > m.due_on;
    const words = m.due_on === null ? `Likely ${about}` : late ? `Likely late: ${about}` : `Likely in time: ${about}`;
    lines.push({ text: `${words} (estimate)`, behind: late });
  }
  return { overdue, lines };
}
