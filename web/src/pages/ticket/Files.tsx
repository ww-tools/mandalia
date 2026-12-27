import { useRef } from "react";
import { API } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";
import { attempt, send } from "../../data/cache.ts";

export function fileSize(bytes: number): string {
  if (bytes < 1000) return `${bytes} bytes`;
  return bytes < 1_000_000 ? `${Math.round(bytes / 1000)} KB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}

export function Files({ ticketKey, files }: { ticketKey: string; files: readonly Attachment[] }) {
  const input = useRef<HTMLInputElement>(null);
  // The pictures a review saved are shown with the review, under "How it was made".
  const own = files.filter((f) => f.added_by === "person");
  const add = async (file: File | undefined): Promise<void> => {
    if (file === undefined) return;
    const body = new FormData();
    body.set("file", file);
    await attempt(send("POST", `/tickets/${ticketKey}/attachments`, body, ["tickets"]));
    if (input.current !== null) input.current.value = "";
  };
  return (
    <section>
      <div className="head">
        <h2>Files</h2>
        <button type="button" className="button bare" onClick={() => input.current?.click()}>
          Add a file
        </button>
        <input ref={input} type="file" hidden aria-label="Add a file" onChange={(event) => void add(event.target.files?.[0])} />
      </div>
      <ul className="ruled">
        {own.map((f) => (
          <li key={f.id} className="linked">
            <a href={`${API}/attachments/${f.id}`} target="_blank" rel="noreferrer">
              {f.name}
            </a>
            <span className="soft small">{fileSize(f.size)}</span>
          </li>
        ))}
      </ul>
      {own.length === 0 && <p className="soft empty-line">None.</p>}
    </section>
  );
}
