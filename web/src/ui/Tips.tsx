import { useEffect, useState } from "react";

interface Tip {
  words: string;
  x: number;
  y: number;
}

/** One tooltip for the whole page: it shows at once beside the pointer, over anything with `data-tip`. */
export function Tips() {
  const [tip, setTip] = useState<Tip | null>(null);
  useEffect(() => {
    const follow = (event: PointerEvent): void => {
      const over = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-tip]") : null;
      setTip(over === null ? null : { words: over.dataset.tip ?? "", x: event.clientX, y: event.clientY });
    };
    const leave = (): void => setTip(null);
    addEventListener("pointermove", follow);
    addEventListener("scroll", leave, true);
    return () => {
      removeEventListener("pointermove", follow);
      removeEventListener("scroll", leave, true);
    };
  }, []);
  if (tip === null) return null;
  // Kept inside the window: left of the pointer on the right half, above it near the bottom.
  const style = {
    ...(tip.x > innerWidth / 2 ? { right: innerWidth - tip.x } : { left: tip.x + 12 }),
    ...(tip.y > innerHeight - 90 ? { bottom: innerHeight - tip.y + 8 } : { top: tip.y + 16 }),
  };
  return (
    <div className="tip small" aria-hidden="true" style={style}>
      {tip.words}
    </div>
  );
}
