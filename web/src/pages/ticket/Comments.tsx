import { useState } from "react";
import { Button } from "../../../../vendor/petal/ui";
import type { Comment } from "../../api/types/Comment.ts";
import { send, sends } from "../../data/cache.ts";
import { actorName } from "../../words/events.ts";
import { ago, useMinute } from "../../words/time.ts";

/** `main` when nothing else on the ticket waits to be pressed. */
export function Comments({ ticketKey, comments, main }: { ticketKey: string; comments: readonly Comment[]; main: boolean }) {
  const [body, setBody] = useState("");
  const now = useMinute();
  const add = async (): Promise<void> => {
    await send("POST", `/tickets/${ticketKey}/comments`, { body }, ["tickets"]);
    setBody("");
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
      <form className="comment-form" onSubmit={sends(add)}>
        <textarea /* petal: Field has no placeholder */
          className="field"
          aria-label="Write a comment"
          placeholder="A comment for Claude"
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
        <Button submit kind={main ? "main" : "second"}>
          Add comment
        </Button>
      </form>
    </section>
  );
}
