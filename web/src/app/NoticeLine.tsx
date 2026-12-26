import { useEffect } from "react";
import { notice } from "../data/notice.ts";
import { useStore } from "../data/store.ts";
import { Button } from "../ui/Button.tsx";

const LONG_ENOUGH_MS = 12_000;

/** The answer to the last thing that was pressed, when it needs words. */
export function NoticeLine() {
  const now = useStore(notice);
  useEffect(() => {
    if (now === null) return;
    const timer = setTimeout(() => notice.set(null), LONG_ENOUGH_MS);
    return () => clearTimeout(timer);
  }, [now]);
  return (
    <div role="status" className="notice-place">
      {now !== null && (
        <div className="notice">
          <p>
            <strong>{now.message}</strong> {now.fix}
          </p>
          <Button kind="bare" onPress={() => notice.set(null)}>
            Close
          </Button>
        </div>
      )}
    </div>
  );
}
