import type { Homework } from "@/types/generated";

/** Homework is overdue when it is still active, has a due date and it is before today. */
export function isOverdue(hw: Pick<Homework, "status" | "dueAt">, today: string): boolean {
  return hw.status === "active" && hw.dueAt != null && hw.dueAt < today;
}

/**
 * Active homework ordering: overdue and dated first by due date ascending,
 * undated last. Stable for equal keys (falls back to creation order input).
 */
export function sortActive(list: Homework[]): Homework[] {
  return [...list].sort((a, b) => {
    if (a.dueAt == null && b.dueAt == null) return 0;
    if (a.dueAt == null) return 1;
    if (b.dueAt == null) return -1;
    return a.dueAt < b.dueAt ? -1 : a.dueAt > b.dueAt ? 1 : 0;
  });
}

/** Split a homework list into active (sorted) and closed (newest check first). */
export function splitHomework(list: Homework[]): { active: Homework[]; closed: Homework[] } {
  const active = sortActive(list.filter((h) => h.status === "active"));
  const closed = list
    .filter((h) => h.status === "closed")
    .sort((a, b) => ((b.checkedAt ?? "") < (a.checkedAt ?? "") ? -1 : 1));
  return { active, closed };
}

export type HomeworkResult = "not_done" | "partial" | "with_errors" | "done";

/** Smart default for the check dialog: «done» closes, anything else carries. */
export function defaultDecision(result: HomeworkResult): "carry" | "close" {
  return result === "done" ? "close" : "carry";
}

/** Wrap-up dialog homework block state: ask when nothing assigned, offer-more otherwise. */
export function wrapUpHwState(assignedHere: boolean): "ask" | "assigned" {
  return assignedHere ? "assigned" : "ask";
}
