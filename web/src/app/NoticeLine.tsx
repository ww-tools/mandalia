import { useEffect } from "react";
import { dismiss, type Notice, notices } from "../data/notice.ts";
import { useStore } from "../data/store.ts";
import { Button } from "../ui/Button.tsx";

const LONG_ENOUGH_MS = 12_000;

function One({ notice }: { notice: Notice }) {
  useEffect(() => {
    const timer = setTimeout(() => dismiss(notice), LONG_ENOUGH_MS);
    return () => clearTimeout(timer);
  }, [notice]);
  return (
    <div className="notice">
      <p>
        <strong>{notice.message}</strong> {notice.fix}
      </p>
      <Button kind="bare" onPress={() => dismiss(notice)}>
        Close
      </Button>
    </div>
  );
}

/** The answers to what was pressed, when they need words, one above the other. */
export function NoticeLine() {
  const now = useStore(notices);
  return (
    <div role="status" className="notice-place">
      {now.map((n) => (
        <One key={`${n.message} ${n.fix}`} notice={n} />
      ))}
    </div>
  );
}
