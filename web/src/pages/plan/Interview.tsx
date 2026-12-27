import { useState } from "react";
import type { PlanDetail } from "../../api/shapes.ts";
import type { InterviewItem } from "../../api/types/InterviewItem.ts";
import { attempt } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { Choices } from "../../ui/Choices.tsx";
import { Form } from "../../ui/Form.tsx";
import { Link } from "../../ui/Link.tsx";
import { answerItem } from "./actions.ts";
import { Said } from "./Said.tsx";

function OwnAnswer({ item, onAnswer }: { item: InterviewItem; onAnswer: (answer: string) => void }) {
  const written = item.answer !== null && !item.ask.options.some((o) => o.label === item.answer);
  const [words, setWords] = useState(written ? (item.answer ?? "") : "");
  const submit = (): void => {
    if (words.trim() !== "") onAnswer(words.trim());
  };
  return (
    <Form className="own-answer" onSend={submit}>
      <label htmlFor="own">Something else</label>
      <input id="own" className="field" value={words} onChange={(event) => setWords(event.target.value)} placeholder="In your own words" autoComplete="off" />
      <button type="submit" className="button">
        Answer with this
      </button>
    </Form>
  );
}

/** One question at a time. Answers of this round can still be changed until the last one is given. */
export function Interview({ detail, address }: { detail: PlanDetail; address: Address }) {
  const [busy, setBusy] = useState(false);
  const round = Math.max(...detail.items.map((i) => i.round));
  const items = detail.items.filter((i) => i.round === round);
  const asked = Number(address.query.get("question"));
  const item = items.find((i) => i.id === asked) ?? items.find((i) => i.answer === null);
  if (item === undefined) return null;
  const at = items.indexOf(item);
  const before = items[at - 1];

  const answer = async (words: string): Promise<void> => {
    setBusy(true);
    const saved = await attempt(answerItem(detail.plan.id, item.id, words).then(() => true));
    setBusy(false);
    if (saved === true) go(withQuery(address, { question: null }));
  };

  return (
    <div className="plan-columns">
      <section className="stack" aria-label="Question">
        <p className="soft figures">
          Question {at + 1} of {items.length}
        </p>
        <h1 className="asked">{item.ask.text}</h1>
        <Choices ask={item.ask} chosen={item.answer} busy={busy} onChoose={(_, label) => void answer(label)} />
        <OwnAnswer key={item.id} item={item} onAnswer={(words) => void answer(words)} />
        <p className="back">{before !== undefined && <Link to={withQuery(address, { question: String(before.id) })}>Back to the question before</Link>}</p>
      </section>
      <Said detail={detail} openRound={round} />
    </div>
  );
}
