import { useState } from "react";
import { Choices, Link } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import type { Question } from "../api/types/Question.ts";
import { dataOf, send, useQuery } from "../data/cache.ts";
import { go } from "../data/url.ts";
import { until } from "../words/time.ts";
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

/** Something only the person can decide, with the buttons that decide it. */
export function QuestionView({ question, source = true }: { question: Question; source?: boolean }) {
  const [busy, setBusy] = useState(false);
  const answer = async (option: number): Promise<void> => {
    setBusy(true);
    try {
      await send("POST", `/questions/${question.id}/answer`, { option }, ["state", "tickets"]);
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
      </div>
    </div>
  );
}
