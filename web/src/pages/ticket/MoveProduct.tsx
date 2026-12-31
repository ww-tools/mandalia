import { useState } from "react";
import { Button, Dialog, Select, toast } from "../../../../vendor/petal/ui";
import type { State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, send } from "../../data/cache.ts";

type Products = State["products"];

/** The product a ticket is in, and the way to another. Asked first: its places in this one stay behind. */
export function MoveProduct({ ticket: t, products }: { ticket: Ticket; products: Products }) {
  const [to, setTo] = useState<Products[number] | null>(null);
  // Kept while the dialog leaves.
  const [asked, setAsked] = useState<Products[number] | null>(null);
  const move = async (into: Products[number]): Promise<void> => {
    setTo(null);
    const moved = await attempt(send<Ticket>("POST", `/tickets/${t.key}/product`, { product: into.key }, ["state", "tickets"]));
    if (moved !== null) toast(`${t.key} is now ${moved.key}. The old number still leads to it.`);
  };
  return (
    <>
      <Select
        quiet
        label="Product"
        items={products.map((p) => ({ id: p.key, name: p.name }))}
        value={products.find((p) => p.id === t.product_id)?.key ?? ""}
        onChoose={(key) => {
          const into = products.find((p) => p.key === key) ?? null;
          setTo(into);
          setAsked(into);
        }}
      />
      <Dialog title={`Move ${t.key} to ${asked?.name ?? ""}?`} open={to !== null} onClose={() => setTo(null)}>
        <p>It gets a new number there. {t.key} keeps leading to it.</p>
        <p>Its milestone, version, area and group stay behind.{t.merged_commit !== null && " So does the way to undo its change."}</p>
        <div className="across">
          <Button kind="main" onPress={() => (to === null ? undefined : move(to))}>
            Move ticket
          </Button>
          <Button onPress={() => setTo(null)}>Cancel</Button>
        </div>
      </Dialog>
    </>
  );
}
