import { Skeleton } from "../../ui/Waiting.tsx";
import { keysOf, STATUS } from "../../words/words.ts";

export function BoardSkeleton() {
  return (
    <div className="board">
      {keysOf(STATUS).map((s) => (
        <section key={s} className="column">
          <h2>{STATUS[s]}</h2>
          <Skeleton rows={5} height={76} />
        </section>
      ))}
    </div>
  );
}
