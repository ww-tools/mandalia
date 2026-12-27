import { useState } from "react";
import type { Comment } from "../../api/types/Comment.ts";
import { attempt, send } from "../../data/cache.ts";
import { Form } from "../../ui/Form.tsx";
import { actorName } from "../../words/events.ts";
import { ago, useMinute } from "../../words/time.ts";

/** `main` when nothing else on the ticket waits to be pressed. */
export function Comments({ ticketKey, comments, main }: { ticketKey: string; comments: readonly Comment[]; main: boolean }) {
  const [body, setBody] = useState("");
  const now = useMinute();
  const add = async (): Promise<void> => {
    const done = await attempt(send("POST", `/tickets/${ticketKey}/comments`, { body }, ["tickets"]));
    if (done !== null) setBody("");
  };
  return (
    <section>
      <div className="head">
        <h2>Comments</h2>
      </div>
      <ul className="ruled">
        {comments.map((c) => (
          <li key={c.id} className="comment">
            <p className="soft small figures">
              {actorName(c.author)}, {ago(c.created_at, now)}
            </p>
            <p className="as-written">{c.body}</p>
          </li>
        ))}
      </ul>
      <Form className="comment-form" onSend={add}>
        <textarea
          className="field"
          aria-label="Write a comment"
          placeholder="A comment for Claude"
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
        <button type="submit" className={main ? "button main" : "button"}>
          Add comment
        </button>
      </Form>
    </section>
  );
}
