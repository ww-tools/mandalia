import { useState } from "react";
import { API } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";

const show = (dialog: HTMLDialogElement | null): void => dialog?.showModal();
const shows = (p: Attachment): string => p.criterion ?? "As the product looked";

/** What a review saw: small beside each other, and one at a time large. */
export function Pictures({ pictures }: { pictures: readonly Attachment[] }) {
  const [large, setLarge] = useState<Attachment | null>(null);
  if (pictures.length === 0) return null;
  return (
    <>
      <ul className="pictures">
        {pictures.map((p) => (
          <li key={p.id}>
            <figure>
              <button type="button" onClick={() => setLarge(p)}>
                <img src={`${API}/attachments/${p.id}`} alt={`What the review saw: ${shows(p)}`} />
              </button>
              <figcaption className="small">{shows(p)}</figcaption>
            </figure>
          </li>
        ))}
      </ul>
      {large !== null && (
        <dialog ref={show} className="large-picture" aria-label={shows(large)} onClose={() => setLarge(null)}>
          <form method="dialog">
            <p>{shows(large)}</p>
            <button type="submit" className="button">
              Close
            </button>
          </form>
          <img src={`${API}/attachments/${large.id}`} alt={`What the review saw: ${shows(large)}`} />
        </dialog>
      )}
    </>
  );
}
