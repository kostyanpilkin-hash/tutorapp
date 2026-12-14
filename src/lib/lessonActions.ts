import { openUrl } from "@tauri-apps/plugin-opener";
import i18n from "@/i18n";
import { api } from "@/lib/api";
import { useToastStore } from "@/stores/toastStore";
import { isRecurrenceInstance, parentLessonId } from "@/lib/recurrence";
import type { Lesson, LessonInput, LessonStatus, PaymentStatus } from "@/types/lesson";
import { lessonToInput } from "@/types/lesson";
import { queryClient } from "@/lib/queryClient";
import { invalidateAppData } from "@/lib/queryKeys";

export function lessonPaymentStatus(lesson: Lesson): PaymentStatus {
  if (lesson.students.length === 0) return lesson.paymentStatus as PaymentStatus;
  return lesson.students.every((s) => s.paymentStatus === "paid") ? "paid" : "unpaid";
}

export function isLessonNow(lesson: Lesson, now = new Date()): boolean {
  const start = new Date(lesson.startAt).getTime();
  const end = start + lesson.durationMinutes * 60_000;
  const t = now.getTime();
  return t >= start && t < end && lesson.status === "scheduled";
}

export function isLessonUpcoming(lesson: Lesson, now = new Date()): boolean {
  return new Date(lesson.startAt).getTime() > now.getTime() && lesson.status === "scheduled";
}

/** Кого исключать из overlap-проверки при редактировании/переносе. */
export function overlapExcludeId(
  lesson: Lesson,
  scope?: "this" | "thisAndFuture" | "all",
): string {
  if (scope === "all" || scope === "thisAndFuture") return parentLessonId(lesson);
  return lesson.id;
}

/**
 * Тосты об авто-списании предоплаты: сравнивает флаги paidViaPrepaid до
 * записи и в сохранённых уроках. Вызывать после invalidateAppData, чтобы
 * баланс в карточке ученика уже обновился.
 */
export async function notifyPrepaidConsumption(before: Lesson | null, savedLessons: Lesson[]): Promise<void> {
  const beforeFlagged = new Set(
    (before?.students ?? []).filter((s) => s.paidViaPrepaid).map((s) => s.studentId),
  );
  const consumed = new Map<string, string>();
  for (const l of savedLessons) {
    for (const s of l.students) {
      if (s.paidViaPrepaid && !beforeFlagged.has(s.studentId)) {
        consumed.set(s.studentId, s.name);
      }
    }
  }
  for (const [studentId, name] of consumed) {
    const fresh = await api.getStudent(studentId).catch(() => null);
    useToastStore.getState().success(
      i18n.t("lesson.prepaidConsumed", { name, count: fresh?.paidLessons ?? 0 }),
    );
  }
}

export async function persistLessonChange(
  lesson: Lesson,
  patch: Partial<LessonInput>,
  opts?: { force?: boolean },
): Promise<Lesson> {
  const base = lessonToInput(lesson);
  const force = opts?.force ?? false;
  const saved = lesson.id.includes("::")
    ? await api.createLesson({
        ...base,
        ...patch,
        recurrenceRule: null,
        recurrenceParentId: parentLessonId(lesson),
        recurrenceInstanceDate: lesson.recurrenceInstanceDate || lesson.startAt,
        force,
      })
    : await api.updateLesson(lesson.id, { ...base, ...patch, force });
  await invalidateAppData(queryClient);
  await notifyPrepaidConsumption(lesson, [saved]);
  return saved;
}

export async function setLessonStatus(
  lesson: Lesson,
  status: LessonStatus,
  paymentStatus?: PaymentStatus,
): Promise<void> {
  const pay = paymentStatus ?? lesson.paymentStatus;
  await persistLessonChange(lesson, {
    status,
    paymentStatus: pay,
    students: lesson.students.map((s) => ({
      studentId: s.studentId,
      cost: s.cost,
      currency: s.currency,
      paymentStatus: paymentStatus ? pay : s.paymentStatus,
    })),
  });
}

export async function setLessonPaid(lesson: Lesson, paid: boolean): Promise<void> {
  const paymentStatus: PaymentStatus = paid ? "paid" : "unpaid";
  await persistLessonChange(lesson, {
    paymentStatus,
    students: lesson.students.map((s) => ({
      studentId: s.studentId,
      cost: s.cost,
      currency: s.currency,
      paymentStatus,
    })),
  });
}

export async function rescheduleLesson(
  lesson: Lesson,
  newStart: Date,
  opts?: { force?: boolean },
): Promise<void> {
  await persistLessonChange(lesson, { startAt: newStart.toISOString() }, opts);
}

export async function openLessonLink(lesson: Lesson): Promise<void> {
  if (lesson.link) await openUrl(lesson.link);
}

export async function copyLessonLink(lesson: Lesson): Promise<boolean> {
  if (!lesson.link) return false;
  await navigator.clipboard.writeText(lesson.link);
  return true;
}

export async function deleteLessonSeries(lesson: Lesson): Promise<{ archiveId: string }> {
  const parentId = parentLessonId(lesson);
  const instanceDate = lesson.recurrenceInstanceDate || lesson.startAt;
  const archiveId = await api.deleteLessonSeriesFromInstance(parentId, instanceDate);
  await invalidateAppData(queryClient);
  return { archiveId };
}

export async function restoreLessonArchive(archiveId: string): Promise<void> {
  await api.restoreLessonArchive(archiveId);
  await invalidateAppData(queryClient);
}

/**
 * Deletes a single lesson. For recurring instances creates a cancelled
 * exception so the slot stays suppressed. Returns an undo callback.
 */
export async function deleteLessonInstance(lesson: Lesson): Promise<{ undo: () => Promise<void> }> {
  const snapshot = lessonToInput(lesson);
  const parentId = parentLessonId(lesson);
  const instanceDate = lesson.recurrenceInstanceDate || lesson.startAt;
  const undoing = (fn: () => Promise<unknown>) => async () => {
    await fn();
    await invalidateAppData(queryClient);
  };

  if (lesson.recurrenceParentId && !lesson.id.includes("::")) {
    await api.updateLesson(lesson.id, { ...snapshot, status: "cancelled" });
    await invalidateAppData(queryClient);
    return { undo: undoing(() => api.updateLesson(lesson.id, snapshot)) };
  }

  if (isRecurrenceInstance(lesson) || lesson.recurrenceRule) {
    const created = await api.createLesson({
      ...snapshot,
      recurrenceRule: null,
      recurrenceParentId: parentId,
      recurrenceInstanceDate: instanceDate,
      status: "cancelled",
      startAt: instanceDate,
    });
    await invalidateAppData(queryClient);
    return { undo: undoing(() => api.deleteLesson(created.id)) };
  }

  await api.deleteLesson(lesson.id);
  await invalidateAppData(queryClient);
  return {
    undo: undoing(() =>
      api.createLesson({
        ...snapshot,
        recurrenceRule: null,
        recurrenceParentId: null,
        recurrenceInstanceDate: null,
      }),
    ),
  };
}

/**
 * Moves a recurring series "this and following" in one backend transaction:
 * the old series keeps everything before the selected slot (even when the
 * new start is earlier), the new series starts at `newStart` with the same
 * weekdays shifted, and future scheduled/cancelled lessons move with it.
 */
export async function rescheduleSeriesFromInstance(
  lesson: Lesson,
  newStart: Date,
  opts?: { force?: boolean },
): Promise<void> {
  const parentId = parentLessonId(lesson);
  const instanceDate = lesson.recurrenceInstanceDate || lesson.startAt;
  if (newStart.getTime() === new Date(instanceDate).getTime()) return;
  const parent = await api.getLesson(parentId);
  await api.splitLessonSeries(
    parentId,
    instanceDate,
    { ...lessonToInput(parent), startAt: newStart.toISOString(), force: opts?.force ?? false },
    null,
  );
  await invalidateAppData(queryClient);
}
