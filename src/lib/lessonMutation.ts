import type { Lesson, LessonInput, LessonStudentInput, PaymentStatus } from "@/types/lesson";

export interface ParticipantDraft {
  selectedIds: string[];
  customGroupCosts: boolean;
  studentCosts: Record<string, { cost: string; currency: string }>;
  cost: string;
  currency: string;
  paymentStatus: PaymentStatus;
}

/**
 * Participant rows for a full lesson replacement (create/update_lesson).
 *
 * The backend fills `null` cost/currency/paymentStatus from the lesson-level
 * values, so `null` means "follow the lesson". For an existing participant we
 * send back its stored values unless the user explicitly changed the
 * corresponding lesson-level field: editing notes or the subject must not
 * reset individual payments or prices.
 */
export function buildParticipantInputs(draft: ParticipantDraft, original: Lesson | null): LessonStudentInput[] {
  const originalPayment = original?.paymentStatus || "unpaid";
  const paymentChanged = original != null && draft.paymentStatus !== originalPayment;
  const lessonCostChanged =
    original != null &&
    (draft.cost !== (original.cost?.toString() || "") ||
      (draft.cost !== "" && draft.currency !== (original.currency || "USD")));
  const originalCustom =
    original != null && original.students.length > 1 && original.students.some((s) => s.cost != null);
  const customChanged = draft.customGroupCosts !== originalCustom;

  return draft.selectedIds.map((id) => {
    const prev = original?.students.find((s) => s.studentId === id);
    const paymentStatus = paymentChanged ? draft.paymentStatus : (prev?.paymentStatus ?? null);

    const sc = draft.studentCosts[id];
    if (draft.customGroupCosts && sc) {
      return {
        studentId: id,
        cost: sc.cost ? Number(sc.cost) : null,
        currency: sc.cost ? sc.currency : null,
        paymentStatus,
      };
    }
    if (prev && !lessonCostChanged && !customChanged) {
      return { studentId: id, cost: prev.cost, currency: prev.currency, paymentStatus };
    }
    return { studentId: id, cost: null, currency: null, paymentStatus };
  });
}

/**
 * Participants written into a series parent (template). One occurrence's
 * individual payments must not become the payment state of every generated
 * slot, so payment follows the lesson-level status as before.
 */
export function templateParticipants(students: LessonStudentInput[]): LessonStudentInput[] {
  return students.map((s) => ({ ...s, paymentStatus: null }));
}

/**
 * Deep equality of two lesson inputs, order-insensitive for participants
 * and reminders. Used to detect "nothing about the lesson itself changed"
 * (e.g. only the student-profile notes edited) — then the series write and
 * the scope question can be skipped entirely. Conservative: any doubt
 * resolves to "different" so a real edit is never silently dropped.
 */
export function sameLessonInput(a: LessonInput, b: LessonInput): boolean {
  const norm = (v: string | null | undefined) => v ?? null;
  if (a.subject !== b.subject) return false;
  if (new Date(a.startAt).getTime() !== new Date(b.startAt).getTime()) return false;
  if (a.durationMinutes !== b.durationMinutes) return false;
  if ((a.cost ?? null) !== (b.cost ?? null)) return false;
  if ((a.cost ?? null) != null && norm(a.currency) !== norm(b.currency)) return false;
  if (norm(a.link) !== norm(b.link)) return false;
  if (a.notes !== b.notes) return false;
  if (a.materials !== b.materials) return false;
  if (norm(a.materialsLink) !== norm(b.materialsLink)) return false;
  if (a.status !== b.status) return false;
  if (a.paymentStatus !== b.paymentStatus) return false;
  if (norm(a.recurrenceRule) !== norm(b.recurrenceRule)) return false;
  const studentsOf = (x: LessonInput) =>
    [...x.students]
      .sort((p, q) => p.studentId.localeCompare(q.studentId))
      .map((s) => `${s.studentId}|${s.cost ?? ""}|${s.currency ?? ""}|${s.paymentStatus ?? ""}`);
  if (studentsOf(a).join(";") !== studentsOf(b).join(";")) return false;
  const remindersOf = (x: LessonInput) => [...x.reminders].sort((p, q) => p - q).join(",");
  if (remindersOf(a) !== remindersOf(b)) return false;
  return true;
}
