import type { PlanDetail } from "../../src/api/shapes.ts";
import type { InterviewItem } from "../../src/api/types/InterviewItem.ts";
import type { Plan } from "../../src/api/types/Plan.ts";

const QUESTIONS: InterviewItem[] = [
  {
    id: 31,
    round: 1,
    position: 0,
    ask: {
      text: "Where will you use it most?",
      options: [
        { label: "On my phone, beside the plants", effect: "Large buttons, made for one hand." },
        { label: "On my computer", effect: "More plants on one screen." },
      ],
      recommended: 0,
    },
    answer: "On my phone, beside the plants",
  },
  {
    id: 32,
    round: 1,
    position: 1,
    ask: {
      text: "How should it know when a plant needs water?",
      options: [
        { label: "I say how many days each plant can wait", effect: "Simple, and always does what you expect." },
        { label: "It learns from when I water", effect: "Nothing to fill in, but it is wrong for the first few weeks." },
        { label: "It looks the plant up by its name", effect: "Needs the internet." },
      ],
      recommended: 0,
    },
    answer: null,
  },
  {
    id: 33,
    round: 1,
    position: 2,
    ask: {
      text: "Should other people in your home be able to use it too?",
      options: [
        { label: "Only me", effect: "The quickest to build." },
        { label: "Everyone on our wifi", effect: "Anyone at home can open it and mark a plant as watered." },
      ],
      recommended: 1,
    },
    answer: null,
  },
];

const DOCUMENT: Plan = {
  name: "Book Club Votes: reading dates",
  key: "BOOK",
  kind: "app",
  purpose: "Members see when the book has to be finished and where the club meets, on the same page as the vote.",
  audience: "The eight members of the club",
  features: [
    "Set the date and the place of the next meeting",
    "Show how many days are left to finish the book",
    "Say who is coming and who is not",
    "Keep the dates of earlier meetings",
  ],
  left_out: ["Reminders by email", "A calendar for more than one club"],
  screens: [
    { id: "vote", name: "The vote", shows: "The vote as it is now, with the next meeting above it." },
    { id: "meeting", name: "The meeting", shows: "Where a member says whether they come." },
    { id: "past", name: "Earlier meetings", shows: "The books that were read, with their dates." },
  ],
  saves: "The meetings and the answers, in the same place as the votes on this computer.",
  internet: true,
  sources: [
    { host: "openlibrary.org", purpose: "It finds the author and the cover of a book from its title." },
    { host: "date.nager.at", purpose: "It knows the holidays, so no meeting is set on one." },
    {
      host: "hardcover.app",
      purpose: "It knows how readers rate a book.",
      key: { name: "HARDCOVER_API_KEY", from: "It is free: sign up at hardcover.app and copy it from your account’s page." },
    },
  ],
  uses: ["pdf-binder"],
  tools: { languages: { python: "3.13.11" }, packages: [] },
  technology: "Book covers are read with Python, because the best tool for reading them is written in it.",
  milestones: [
    { name: "One meeting", try_it: "Set a date and see the days count down on the vote page." },
    { name: "Who is coming", try_it: "Open the page as two members and answer differently." },
  ],
  assumptions: ["Meetings are in the evening, so a day counts until midnight.", "The person who starts the vote sets the date."],
};

const SHELL = (title: string, body: string): string =>
  `<!doctype html><meta charset="utf-8"><title>${title}</title><style>body{font:17px/1.5 Georgia,serif;margin:0;color:#23302a;background:#f6f8f4}header{background:#2f5d4a;color:#fff;padding:18px 28px;font-size:22px}main{padding:24px 28px;max-width:760px}li{display:flex;justify-content:space-between;padding:14px 0;border-bottom:1px solid #cdd8cf}ul{padding:0;margin:16px 0}button{font:inherit;background:#2f5d4a;color:#fff;border:0;padding:8px 18px}</style><header>${title}</header><main>${body}</main>`;

export const SCREENS: Record<string, string> = {
  vote: SHELL(
    "Book Club Votes",
    "<p>We meet on Thursday 14 January at Ana’s. <b>20 days left to finish “Piranesi”.</b></p><h2>What do we read next?</h2><ul><li>The Left Hand of Darkness <button>Vote</button></li><li>Stoner <button>Vote</button></li><li>A Month in the Country <button>Vote</button></li><li>The Summer Book <button>Vote</button></li></ul>",
  ),
  meeting: SHELL(
    "Thursday 14 January",
    "<h2>At Ana’s, half past seven</h2><p><button>I am coming</button> <button>I cannot come</button></p><ul><li>Ana <span>coming</span></li><li>Tomas <span>coming</span></li><li>Ines <span>cannot come</span></li><li>Joel <span>no answer yet</span></li></ul>",
  ),
  past: SHELL(
    "Earlier meetings",
    "<ul><li>The Remains of the Day <span>10 December</span></li><li>Gilead <span>12 November</span></li><li>Hamnet <span>8 October</span></li></ul>",
  ),
};

export function planDetails(ago: (minutes: number) => string): Map<number, PlanDetail> {
  const plan = { request: "Show when we meet and how long is left to finish the book", notes: [], problem: null, created_at: ago(400), approved_at: null };
  return new Map<number, PlanDetail>([
    [2, { plan: { ...plan, id: 2, product_id: 2, state: "draft", document: DOCUMENT }, items: [], screens: Object.keys(SCREENS), attempts: [] }],
    [
      3,
      {
        plan: { ...plan, id: 3, product_id: 3, state: "interview", document: null, request: "Keep track of my plants and tell me which ones need water today" },
        items: structuredClone(QUESTIONS),
        screens: [],
        attempts: [],
      },
    ],
  ]);
}

export function thinking(ago: (minutes: number) => string, plan: number, product: number): PlanDetail["attempts"] {
  return [
    {
      id: 900,
      product_id: product,
      plan_id: plan,
      ticket_id: null,
      kind: "plan",
      state: "running",
      outcome: null,
      model: "claude-opus-5-6",
      fresh: true,
      returned: false,
      detail: null,
      fingerprint: null,
      progress: "Drawing the screen where a plant is watered",
      findings: null,
      input_commit: null,
      output_commit: null,
      started_at: ago(1.4),
      last_progress_at: ago(0.1),
      finished_at: null,
      tokens_in: 0,
      tokens_out: 0,
      cost: null,
      helpers: 0,
    },
  ];
}
