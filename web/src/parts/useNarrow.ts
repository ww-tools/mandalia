import { useSyncExternalStore } from "react";

/** Whether the window is as `query` says, and again whenever that changes. Petal does not hand out its own. */
export function /* petal: Petal hands out its useMatches at no address */ useNarrow(query: string): boolean {
  return useSyncExternalStore(
    (tell) => {
      const list = matchMedia(query);
      list.addEventListener("change", tell);
      return () => list.removeEventListener("change", tell);
    },
    () => matchMedia(query).matches,
  );
}
