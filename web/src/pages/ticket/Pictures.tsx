import { useState } from "react";
import { Button, Dialog } from "../../../../vendor/petal/ui";
import { API } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";

const shows = (p: Attachment): string => (p.added_by === "review" ? (p.criterion ?? "As the product looked") : p.name);
const told = (p: Attachment): string => (p.added_by === "review" ? `What the review saw: ${shows(p)}` : p.name);

/** What a review saw, or the pictures of an answer: small beside each other, and one at a time large. */
export function Pictures({ pictures }: { pictures: readonly Attachment[] }) {
  const [large, setLarge] = useState<Attachment | null>(null);
  if (pictures.length === 0) return null;
  return (
    <>
      <ul className="pictures">
        {pictures.map((p) => (
          <li key={p.id}>
            <figure>
              <button type="button" aria-haspopup="dialog" onClick={() => setLarge(p)}>
                <img src={`${API}/attachments/${p.id}`} alt={told(p)} />
              </button>
              <figcaption className="small">{shows(p)}</figcaption>
            </figure>
          </li>
        ))}
      </ul>
      <div className="large-picture">
        <Dialog title={large === null ? "" : shows(large)} open={large !== null} onClose={() => setLarge(null)}>
          {large !== null && <img src={`${API}/attachments/${large.id}`} alt={told(large)} />}
          <p>
            <Button onPress={() => setLarge(null)}>Close</Button>
          </p>
        </Dialog>
      </div>
    </>
  );
}
