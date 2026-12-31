import { API } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";
import type { Comment } from "../../api/types/Comment.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { send } from "../../data/cache.ts";
import { useDraft } from "../../data/draft.ts";
import { Reply } from "../../parts/Reply.tsx";
import { actorName } from "../../words/events.ts";
import { fileSize, isPicture } from "../../words/files.ts";
import { ago, useMinute } from "../../words/time.ts";
import { Pictures } from "./Pictures.tsx";

/** The files that came with a comment or an answer. */
function Attached({ files }: { files: readonly Attachment[] }) {
  const others = files.filter((f) => !isPicture(f.media_type));
  return (
    <>
      <Pictures pictures={files.filter((f) => isPicture(f.media_type))} />
      {others.map((f) => (
        <p key={f.id}>
          <a href={`${API}/attachments/${f.id}`} target="_blank" rel="noreferrer">
            {f.name}
          </a>{" "}
          <span className="soft small">{fileSize(f.size)}</span>
        </p>
      ))}
    </>
  );
}

interface Props {
  ticket: Ticket;
  comments: readonly Comment[];
  files: readonly Attachment[];
  /** When nothing else on the ticket waits to be pressed. */
  main: boolean;
}

/** What was said on the ticket, answers to its questions among it. */
export function Comments({ ticket: t, comments, files, main }: Props) {
  // Under the id, which a move to another product keeps. Drafts used to be under the number.
  const draft = useDraft(
    `comment-${t.id}`,
    [t.key, ...t.old_keys].map((k) => `comment-${k}`),
  );
  const now = useMinute();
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
            {c.asked !== null && <p className="soft">Answer to “{c.asked}”</p>}
            {c.chose !== null && <p>Chose “{c.chose}”</p>}
            {c.body !== "" && <p className="as-written">{c.body}</p>}
            <Attached files={files.filter((f) => f.comment_id === c.id)} />
          </li>
        ))}
      </ul>
      <div className="comment-form">
        <Reply
          draft={draft}
          label="A comment for Claude"
          send="Add comment"
          kind={main ? "main" : "second"}
          onSend={(body) => send("POST", `/tickets/${t.key}/comments`, body, ["tickets"])}
        />
      </div>
    </section>
  );
}
