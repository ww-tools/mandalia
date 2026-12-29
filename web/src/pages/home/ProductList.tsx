import { useLayoutEffect, useRef, useState } from "react";
import type { MenuItem } from "../../../../vendor/petal/ui";
import { moved } from "../../../../vendor/petal/ui/order.ts";
import { useReorder } from "../../../../vendor/petal/ui/useReorder.ts";
import type { Usual } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { saveOrder } from "../../data/productOrder.ts";
import { Handle } from "../../parts/Handle.tsx";
import { ProductRow } from "./ProductRow.tsx";

/** "Your products", in the person's own order. */
export function ProductList({ products, usual, underWay }: { products: readonly ProductCard[]; usual: Usual; underWay: readonly Ticket[] }) {
  const order = products.map((p) => p.id);
  const reorder = (next: readonly ProductCard[]): void =>
    saveOrder(
      order,
      next.map((p) => p.id),
    );
  const { list, grip, offset, held, said } = useReorder(
    products,
    (p) => String(p.id),
    (p) => p.name,
    reorder,
  );
  const [told, setTold] = useState("");
  const many = products.length > 1;

  // A row that changes place can take the focus from its handle.
  const focused = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (focused.current !== undefined && document.activeElement === document.body)
      list.current?.querySelector<HTMLElement>(`li[data-id="${focused.current}"] .handle > button`)?.focus();
  });

  const movesOf = (p: ProductCard, at: number): MenuItem[] => {
    const to = (place: number): void => {
      reorder(moved(products, at, place));
      setTold(`${p.name} moved to place ${place + 1} of ${products.length}.`);
    };
    return [
      { name: "Move up", disabled: at === 0, act: () => to(at - 1) },
      { name: "Move down", disabled: at === products.length - 1, act: () => to(at + 1) },
      { name: "Move to the top", disabled: at === 0, act: () => to(0) },
    ];
  };

  return (
    <>
      <ul
        ref={list}
        className={["ruled", many && "movable", held && "sorting"].filter(Boolean).join(" ")}
        onFocus={(event) => {
          focused.current = event.target.closest("li[data-id]")?.getAttribute("data-id") ?? undefined;
        }}
        onBlur={(event) => {
          if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) focused.current = undefined;
        }}>
        {products.map((p, at) => {
          const id = String(p.id);
          const by = offset(id);
          return (
            <ProductRow
              key={p.id}
              product={p}
              usual={usual}
              work={underWay.filter((t) => t.product_id === p.id && t.working_on !== null)}
              lifted={held?.id === id}
              by={by}
              handle={many && <Handle label={`Move ${p.name}`} items={movesOf(p, at)} onDrag={grip(id).onPointerDown} />}
            />
          );
        })}
      </ul>
      <p className="unseen" aria-live="assertive">
        {said}
      </p>
      <p className="unseen" aria-live="polite">
        {told}
      </p>
    </>
  );
}
