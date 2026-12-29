import { useState } from "react";
import { Choices, Link } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import type { Question } from "../api/types/Question.ts";
import { dataOf, send, useQuery } from "../data/cache.ts";
import { useDraft } from "../data/draft.ts";
import { go } from "../data/url.ts";
import { until } from "../words/time.ts";
import { Reply } from "./Reply.tsx";
import { Added } from "./Sites.tsx";
import "./question.css";

function Source({ question }: { question: Question }) {
  const state = dataOf(useQuery<State>("/state"));
  const product = state?.products.find((p) => p.id === question.product_id);
  if (question.ticket_key !== null)
    return (
      <p className="small">
        <Link go={go} href={`/ticket/${question.ticket_key}`}>
          {question.ticket_key}, {question.ticket_title}
        </Link>
      </p>
    );
  if (question.product_name === null) return null;
  return (
    <p className="small">
      {product === undefined ? (
        question.product_name
      ) : (
        <Link go={go} href={`/products/${product.key}`}>
          {question.product_name}
        </Link>
      )}
    </p>
  );
}

/** Something only the person can decide, with the buttons that decide it and, for a ticket, room for their own words. */
export function QuestionView({ question, source = true }: { question: Question; source?: boolean }) {
  const [busy, setBusy] = useState(false);
  const draft = useDraft(`question-${question.id}`);
  // Only a question about a ticket has a builder who reads them.
  const own = question.ticket_id !== null;
  const post = (body: unknown) => send("POST", `/questions/${question.id}/answer`, body, ["state", "tickets"]);
  const answer = async (option: number): Promise<void> => {
    setBusy(true);
    try {
      const along = own && !draft.empty;
      await post(along ? draft.form(option) : { option });
      if (along) draft.clear();
    } finally {
      setBusy(false);
    }
  };
  const { options, recommended } = question.ask;
  const fallback = options[recommended];
  return (
    <div className="question">
      <div className="stack question-text">
        <h3>{question.ask.text}</h3>
        {question.why !== "" && <p>{question.why}</p>}
        {question.default_at !== null && fallback !== undefined && (
          <p className="small">
            Without an answer by {until(question.default_at)}, “{fallback.label}” is chosen.
          </p>
        )}
        {source && <Source question={question} />}
      </div>
      <div className="stack">
        <Choices label={question.ask.text} choices={options} recommended={recommended} busy={busy} onChoose={answer} />
        <Added ask={question.ask} />
        {own && !draft.empty && <p className="small">What you wrote and added goes along if you press a choice.</p>}
        {own && <Reply draft={draft} label="Or answer in your own words" send="Send answer" onSend={post} />}
      </div>
    </div>
  );
}
