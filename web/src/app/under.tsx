// The line under the top bar, which says where one is and stays in sight with it (TopBar's `under`). A page puts its
// filters or tabs there; the bar belongs to the app, so they are sent up to it.
import { type ReactNode, useLayoutEffect } from "react";
import { createPortal } from "react-dom";
import { createStore, useStore } from "../data/store.ts";

const users = createStore(0);
const place = createStore<HTMLElement | null>(null);

/** What TopBar is given: nothing while no page has anything to put there. */
export function useUnderLine(): ReactNode {
  return useStore(users) > 0 ? <div ref={place.set} /> : undefined;
}

export function Under({ children }: { children: ReactNode }) {
  useLayoutEffect(() => {
    users.set(users.get() + 1);
    return () => users.set(users.get() - 1);
  }, []);
  const at = useStore(place);
  return at === null ? null : createPortal(children, at);
}
