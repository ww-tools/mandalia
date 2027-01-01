import { useRef, useState } from "react";
import type { ProductDetail } from "../../api/shapes.ts";
import type { MilestoneEdit } from "../../api/types/MilestoneEdit.ts";
import { attempt, put, send } from "../../data/cache.ts";

/** A milestone's last day moved: what it becomes, and what it was. */
export interface Ends {
  product: string;
  id: number;
  name: string;
  /** The day it had before. */
  before: string | null;
  day: string | null;
}

/**
 * Moving the ends of milestones. One save of a milestone is on its way at a time, followed by the latest day asked for,
 * so that the answers cannot come in the wrong order. `moving` is what to show meanwhile. `changed` is what can be taken
 * back: to the day before the first move, however many followed while that one was being saved.
 */
export function useEnds() {
  const [changed, setChanged] = useState<Ends | null>(null);
  const [moving, setMoving] = useState<ReadonlyMap<number, string | null>>(new Map());
  const undo = useRef<Ends | null>(null);
  const wanted = useRef(new Map<number, Ends>());

  const tell = (next: Ends | null): void => {
    undo.current = next;
    setChanged(next);
  };
  const show = (): void => setMoving(new Map([...wanted.current].map(([id, e]) => [id, e.day])));

  const saveAll = async (first: Ends): Promise<void> => {
    const { id, product } = first;
    let saved = first.before;
    let next = first;
    for (;;) {
      const body: MilestoneEdit = { due_on: next.day };
      const done = (await attempt(send("PATCH", `/milestones/${id}`, body, ["tickets", "state"]))) !== null;
      if (done) saved = next.day;
      const latest = wanted.current.get(id) ?? next;
      // A refused day ends it, unless another was asked for since.
      if (latest === next) break;
      next = latest;
    }
    put<ProductDetail>(`/products/${product}`, (d) => ({ ...d, milestones: d.milestones.map((m) => (m.id === id ? { ...m, due_on: saved } : m)) }));
    wanted.current.delete(id);
    show();
    const back = undo.current;
    if (back?.id === id) tell(back.before === saved ? null : { ...back, day: saved });
  };

  const move = (next: Ends): void => {
    if (next.day === next.before) return;
    const change = { ...next, before: undo.current?.id === next.id ? undo.current.before : next.before };
    const busy = wanted.current.has(next.id);
    wanted.current.set(next.id, change);
    tell(change);
    show();
    // What the milestone has now, not the day Undo goes back to, is what stands if this is refused.
    if (!busy) void saveAll({ ...change, before: next.before }).catch(() => undefined);
  };

  return { changed, moving, move };
}
