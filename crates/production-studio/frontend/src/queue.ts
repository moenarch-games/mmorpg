// What a queue task is (#1691): a new candidate a producer made, or content the game already
// ships, submitted to be reviewed as it is (an established task).

import type { Summary } from "./api";

export type KindFilter = "all" | "candidate" | "established";

export const KIND_FILTERS: { value: KindFilter; label: string }[] = [
  { value: "all", label: "New and established" },
  { value: "candidate", label: "New candidates" },
  { value: "established", label: "Established (shipped)" },
];

/** Whether `task` is shown under `kind`; a studio that predates the flag sends none, which is a candidate. */
export function matchesKind(task: Pick<Summary, "established">, kind: KindFilter): boolean {
  return kind === "all" || (kind === "established") === (task.established === true);
}
