import { type RefObject, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { still } from "../../../../vendor/petal/ui/motion.ts";

interface Props {
  /** Something inside the column's cards, to find the column from. */
  inside: RefObject<HTMLElement | null>;
  /** The column's name, which tells its button from an open ticket's. */
  name: string;
}

/**
 * A column's own way back to its top, on a line of its own under the cards of a column longer than twice its height.
 * Petal's BackToTop looks for a free place among what is shown, and cards that follow one another without a gap leave
 * none. The line stays while the column is long and only its button comes and goes, so nothing moves while scrolling.
 */
export function ColumnToTop({ inside, name }: Props) {
  const line = useRef<HTMLDivElement>(null);
  const [column, setColumn] = useState<HTMLElement | null>(null);
  const [long, setLong] = useState(false);
  const [past, setPast] = useState(false);

  useEffect(() => {
    const body = inside.current?.closest<HTMLElement>(".column-body");
    const around = body?.parentElement;
    if (!body || !around) return;
    setColumn(around);
    let frame = 0;
    const measure = (): void => {
      frame = 0;
      // Against the height without the line, or the line would decide about itself and come and go.
      const height = body.clientHeight + (line.current?.offsetHeight ?? 0);
      setLong(body.scrollHeight > 2 * height);
      setPast(body.scrollTop > body.clientHeight);
    };
    const soon = (): void => {
      frame ||= requestAnimationFrame(measure);
    };
    const sizes = new ResizeObserver(soon);
    sizes.observe(body);
    for (const child of body.children) sizes.observe(child);
    body.addEventListener("scroll", soon, { passive: true });
    measure();
    return () => {
      cancelAnimationFrame(frame);
      sizes.disconnect();
      body.removeEventListener("scroll", soon);
    };
  }, [inside]);

  if (!column || !long) return null;
  const up = (): void => {
    const body = column.querySelector<HTMLElement>(".column-body");
    if (!body) return;
    // The keyboard first, so that the next Tab is the column's first card.
    body.focus({ preventScroll: true });
    body.scrollTo({ top: 0, behavior: still() ? "instant" : "smooth" });
  };
  return createPortal(
    <div ref={line} className="column-to-top">
      <button // petal: BackToTop finds no place among a column's cards, see above
        type="button"
        className="to-top"
        style={past ? undefined : { visibility: "hidden" }}
        aria-label={`Back to top of ${name}`}
        onClick={up}>
        <span aria-hidden="true">↑</span>
      </button>
    </div>,
    column,
  );
}
