// Answers of the engine that are not generated from Rust. See docs/api.md.
import type { AreaRow } from "./types/AreaRow.ts";
import type { Attachment } from "./types/Attachment.ts";
import type { Attempt } from "./types/Attempt.ts";
import type { Comment } from "./types/Comment.ts";
import type { Edit } from "./types/Edit.ts";
import type { Event } from "./types/Event.ts";
import type { InterviewItem } from "./types/InterviewItem.ts";
import type { KeyState } from "./types/KeyState.ts";
import type { Libraries } from "./types/Libraries.ts";
import type { Link } from "./types/Link.ts";
import type { Measured } from "./types/Measured.ts";
import type { MilestoneRow } from "./types/MilestoneRow.ts";
import type { NewTicket } from "./types/NewTicket.ts";
import type { PlanRow } from "./types/PlanRow.ts";
import type { Problem } from "./types/Problem.ts";
import type { Product } from "./types/Product.ts";
import type { ProductCard } from "./types/ProductCard.ts";
import type { Question } from "./types/Question.ts";
import type { Release } from "./types/Release.ts";
import type { Schedule } from "./types/Schedule.ts";
import type { Settings } from "./types/Settings.ts";
import type { Ticket } from "./types/Ticket.ts";
import type { Usage } from "./types/Usage.ts";

export interface Usual {
  plan: number | null;
  build: number | null;
  check: number | null;
  review: number | null;
}

export interface Publishing {
  product: string;
  state: "preparing" | "sign_in" | "publishing" | "done" | "failed";
  since: string;
  /** Cloudflare's page and the code to enter there, while signing in. */
  link: string | null;
  code: string | null;
  /** The public address when done, or what went wrong. */
  message: string | null;
}

export interface Updating {
  state: "downloading" | "backing_up" | "installing" | "done" | "failed";
  version: string;
  since: string;
  /** The backup made before installing. */
  backup: string | null;
  /** The whole explanation, when it failed. */
  message: string | null;
}

export interface GitHub {
  state: "idle" | "starting" | "waiting" | "choose_place" | "connected" | "failed";
  /** GitHub's page and the code to enter there, while signing in. */
  link: string | null;
  code: string | null;
  account: string | null;
  /** The own account first, then the organizations. */
  places: string[];
  /** Where new repositories go. */
  place: string | null;
  /** Why it failed, or what else the person should know. */
  message: string | null;
}

export interface Phone {
  state: "off" | "starting" | "sign_in" | "approve" | "https" | "connected" | "signed_out" | "unreachable" | "failed";
  /** Tailscale's page for the next step. */
  link: string | null;
  address: string | null;
}

/** One row of work hours as it stands now. */
export interface HoursLine {
  open: boolean;
  /** When it goes on. Null while open, and when no hour is chosen. */
  next: string | null;
  /** What would start but for the hours. */
  waiting: number;
  /** Set while the person's "Work now" holds. */
  lifted_until: string | null;
}

export interface State {
  hours: { tickets: HoursLine; hunts: HoursLine };
  version: string;
  settings: Settings;
  products: ProductCard[];
  questions: Question[];
  /** Finished milestones the person has not said they tried. */
  to_try: MilestoneRow[];
  problems: Problem[];
  usage: Usage[];
  /** `checked` is false until Claude has been asked once, so `signed_in` means nothing before that. */
  claude: { signed_in: boolean; checked: boolean; ends_at: string | null };
  github: { connected: boolean };
  publishing: Publishing | null;
  updating: Updating | null;
  paused_until: string | null;
  /** The tickets built at once, only when that is fewer than one for each product. */
  takes_turns: number | null;
  /** Ready tickets wait until more memory is free. */
  waits_for_memory: boolean;
  /** The products whose apps take the room a ready ticket needs. Often empty. */
  apps_in_the_way: string[];
  usual: Usual;
}

/** What a new name would change: the short name it would have, the one that is taken, whether it keeps
 * things in the browser, its folder and whether that can be renamed, and its repository's new name. */
export interface Renaming {
  address: string;
  taken: string | null;
  browser: boolean;
  folder: [string, boolean] | null;
  repository: string | null;
}

export interface ProductDetail {
  product: Product;
  plans: PlanRow[];
  milestones: MilestoneRow[];
  components: AreaRow[];
  releases: Release[];
  /** Where its versions are to be seen outside mandalia; `github` by version. */
  version_pages: { download: string | null; github: Record<number, string> };
  schedules: Schedule[];
  /** The keys its sources ask for. */
  keys: KeyState[];
  events: Event[];
  libraries: Libraries;
  address: string;
  /** Names of the products that use this one. */
  used_by: string[];
}

export interface PlanDetail {
  plan: PlanRow;
  items: InterviewItem[];
  screens: string[];
  attempts: Attempt[];
}

export interface TicketDetail {
  ticket: Ticket;
  links: Link[];
  comments: Comment[];
  attachments: Attachment[];
  attempts: Attempt[];
  events: Event[];
  children: Ticket[];
  question: Question | null;
  /** Of a ticket from a performance hunt: what its builder measured, once it has. */
  measured: Measured | null;
}

export interface SignIn {
  state: "idle" | "starting" | "waiting_for_code" | "checking" | "done" | "failed";
  link: string | null;
  message: string | null;
}

export interface Backup {
  file: string;
  size: number;
  at: string;
}

export interface Update {
  current: string;
  /** Null when updating is off, or when looking did not work. */
  latest: string | null;
  notes: string;
  /** Why it could not look, or why the newest release is not used. */
  trouble: string | null;
}

export type Topic = "state" | "tickets" | "plan" | "attempt";

export interface StreamMessage {
  topic: Topic;
  product: number | null;
  id: number | null;
}

/** Only the fields that change. A missing field is left alone; null clears it. */
export type Change = Partial<Edit>;

/** The engine fills in what is missing. */
export type TicketDraft = Pick<NewTicket, "product" | "title"> & Partial<NewTicket>;
