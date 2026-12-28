import { toast } from "../../../vendor/petal/ui";
import { Refusal, Unreachable } from "../api/client.ts";

/** Says why something that was pressed did not work. */
export function notify(error: unknown): void {
  if (error instanceof Refusal || error instanceof Unreachable) toast(error.message, "problem");
  else toast(error instanceof Error ? `That did not work. ${error.message}` : "That did not work.", "problem");
}
