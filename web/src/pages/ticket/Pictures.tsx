import { useState } from "react";
import { Button, Dialog } from "../../../../vendor/petal/ui";
import { API } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";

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
              <button type="button" aria-haspopup="dialog" onClick={() => setLarge(p)}>
                <img src={`${API}/attachments/${p.id}`} alt={`What the review saw: ${shows(p)}`} />
              </button>
              <figcaption className="small">{shows(p)}</figcaption>
            </figure>
          </li>
        ))}
      </ul>
      <div className="large-picture">
        <Dialog title={large === null ? "" : shows(large)} open={large !== null} onClose={() => setLarge(null)}>
          {large !== null && <img src={`${API}/attachments/${large.id}`} alt={`What the review saw: ${shows(large)}`} />}
          <p>
            <Button onPress={() => setLarge(null)}>Close</Button>
          </p>
        </Dialog>
      </div>
    </>
  );
}
