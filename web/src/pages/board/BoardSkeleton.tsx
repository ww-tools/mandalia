import { ScrollColumns, Skeleton } from "../../../../vendor/petal/ui";
import { keysOf, STATUS } from "../../words/words.ts";

export function BoardSkeleton() {
  return (
    <div className="board">
      <ScrollColumns label="Board" columns={keysOf(STATUS).map((s) => ({ id: s, name: STATUS[s], children: <Skeleton rows={5} height={76} /> }))} />
    </div>
  );
}
