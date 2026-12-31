import { useEffect } from "react";
import { Toasts } from "../../../vendor/petal/ui";

/**
 * Keeps the pile from getting lower under a resting pointer. Without it, closing the top message leaves the pointer
 * above the pile, which then folds up over the older ones. Goes when Petal's messages do this themselves.
 */
function holdPile(): () => void {
  let release = (): void => {};
  const closing = (event: MouseEvent): void => {
    const button = (event.target as Element).closest(".toasts button");
    const pile = button?.closest<HTMLElement>(".toast-pile");
    const box = pile?.parentElement;
    // Not for a key (no click count) or a finger (the pile is then not pointed at).
    if (!pile || !box || event.detail === 0 || !box.matches(":hover")) return;
    if ((event as PointerEvent).pointerType === "touch") return;
    release();
    pile.style.minHeight = `${pile.offsetHeight}px`;
    // Folded after all (a dialog opened or closed) or empty: nothing unseen may stay over the page.
    const watch = new MutationObserver(() => {
      if (box.dataset.open === "false" || !pile.querySelector(".toast")) release();
    });
    watch.observe(box, { attributeFilter: ["data-open"] });
    watch.observe(pile, { childList: true });
    const left = (e: Event): void => {
      if (e.target === box) release();
    };
    document.addEventListener("pointerleave", left, true);
    release = () => {
      watch.disconnect();
      document.removeEventListener("pointerleave", left, true);
      pile.style.minHeight = "";
    };
  };
  // Before React closes the message, while the pile still has its height.
  document.addEventListener("click", closing, true);
  return () => {
    release();
    document.removeEventListener("click", closing, true);
  };
}

/** Petal's messages, as mandalia shows them: the pile stays spread out after one is closed by mouse. */
export function Messages() {
  useEffect(holdPile, []);
  return <Toasts />;
}
