import { useState } from "react";
import type { Question } from "../api/types/Question.ts";
import { attempt, send } from "../data/cache.ts";
import { until } from "../words/time.ts";
import { Choices } from "./Choices.tsx";
import { Link } from "./Link.tsx";
import "./question.css";

function Source({ question }: { question: Question }) {
  if (question.ticket_key !== null)
    return (
      <p className="small">
        <Link to={`/ticket/${question.ticket_key}`}>
          {question.ticket_key}, {question.ticket_title}
        </Link>
      </p>
    );
  return question.product_name === null ? null : <p className="small">{question.product_name}</p>;
}

/** Something only the person can decide, with the buttons that decide it. */
export function QuestionView({ question, source = true }: { question: Question; source?: boolean }) {
  const [busy, setBusy] = useState(false);
  const answer = async (option: number): Promise<void> => {
    setBusy(true);
    await attempt(send("POST", `/questions/${question.id}/answer`, { option }, ["state", "tickets"]));
    setBusy(false);
  };
  const fallback = question.ask.options[question.ask.recommended];
  return (
    <div className="question on-need">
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
      <Choices ask={question.ask} busy={busy} onChoose={(i) => void answer(i)} />
    </div>
  );
}
