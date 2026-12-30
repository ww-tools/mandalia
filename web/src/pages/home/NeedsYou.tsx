import { useState } from "react";
import { Button } from "../../../../vendor/petal/ui";
import type { Question } from "../../api/types/Question.ts";
import { QuestionView } from "../../parts/QuestionView.tsx";

/** The first question is open; the others are one line each until they are pressed. */
export function NeedsYou({ questions }: { questions: readonly Question[] }) {
  const [chosen, setChosen] = useState<number | null>(null);
  const open = questions.find((q) => q.id === chosen) ?? questions[0];
  return (
    <section className="need-box" aria-labelledby="needs-you">
      <h2 id="needs-you" className="needs">
        {questions.length === 1 ? "One question for you" : `${questions.length} questions for you`}
      </h2>
      <ul className="needs-list">
        {questions.map((q) => (
          <li key={q.id}>
            {q === open ? (
              <QuestionView question={q} />
            ) : (
              <Button kind="bare" className="folded" expanded={false} onPress={() => setChosen(q.id)}>
                <span className="folded-line">
                  <span className="serif">{q.ask.text}</span>
                  <span className="small">{q.ticket_key ?? q.product_name}</span>
                </span>
              </Button>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
