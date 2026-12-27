/** Folds a row away while it is being removed. A refused removal brings it back. */
export async function collapsing(from: Element, remove: () => Promise<unknown>): Promise<unknown> {
  const row = from.closest("li");
  const still = document.documentElement.dataset.still === "true" || matchMedia("(prefers-reduced-motion: reduce)").matches;
  const folding = still
    ? undefined
    : row?.animate?.(
        [
          { height: `${row.offsetHeight}px`, overflow: "hidden" },
          { height: 0, minHeight: 0, paddingBlock: 0, opacity: 0, overflow: "hidden" },
        ],
        { duration: 180, easing: "ease", fill: "forwards" },
      );
  try {
    const answer = await remove();
    if (answer === false) folding?.cancel();
    return answer;
  } catch (error) {
    folding?.cancel();
    throw error;
  }
}
