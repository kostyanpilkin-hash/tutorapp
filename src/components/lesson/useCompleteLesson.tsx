import { useTranslation } from "react-i18next";
import { useQuery } from "@tanstack/react-query";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { setLessonPaid, setLessonStatus, lessonPaymentStatus } from "@/lib/lessonActions";
import { lessonIdentity } from "@/lib/review-utils";
import { useToastStore } from "@/stores/toastStore";
import { useWrapUpStore, useWrapupEnabled } from "@/components/lesson/LessonWrapUpDialog";
import type { Lesson } from "@/types/lesson";

/**
 * Единый путь отметки «Проведено»: если есть о чём спросить — оплата,
 * домашка или отзывы — открывает итоговый диалог, иначе просто пишет статус.
 * Используется и контекстным меню, и быстрыми кнопками «Сегодня»: ритуал
 * не зависит от того, откуда нажали.
 */
export function useCompleteLesson() {
  const { t } = useTranslation();
  const wrapupEnabled = useWrapupEnabled();
  const studentsQuery = useQuery({
    queryKey: keys.students.all(false),
    queryFn: () => api.getStudents(false),
  });

  const run = async (fn: () => Promise<void>, okMessage: string) => {
    try {
      await fn();
      useToastStore.getState().info(okMessage);
    } catch {
      // api already toasts errors
    }
  };

  return (lesson: Lesson) => {
    const billable =
      Number(lesson.cost ?? 0) > 0 || lesson.students.some((st) => Number(st.cost ?? 0) > 0);
    const students = studentsQuery.data ?? [];
    const members = lesson.students
      .map((st) => students.find((x) => x.id === st.studentId))
      .filter((x) => x != null);
    const coveredByPrepaid =
      members.length > 0 && members.every((m) => (m.paidLessons ?? 0) > 0);
    const paymentNeeded = lessonPaymentStatus(lesson) === "unpaid" && billable && !coveredByPrepaid;
    const hwApplicable = wrapupEnabled && lesson.students.length === 1;
    const reviewsApplicable = wrapupEnabled && lesson.students.length > 0;
    if (paymentNeeded || hwApplicable || reviewsApplicable) {
      const identity = reviewsApplicable ? lessonIdentity(lesson) : null;
      useWrapUpStore.getState().open({
        showPayment: paymentNeeded,
        studentId: hwApplicable ? lesson.students[0].studentId : undefined,
        lessonKey: hwApplicable ? lesson.id : undefined,
        reviewsCtx: identity
          ? {
              lessonRowId: identity.lessonRowId,
              lessonDate: identity.lessonDate,
              students: lesson.students.map((st) => ({ studentId: st.studentId, name: st.name })),
            }
          : undefined,
        onConfirm: (paid) =>
          void run(async () => {
            await setLessonStatus(lesson, "completed");
            if (paid) await setLessonPaid(lesson, true);
          }, t("today.markedCompleted")),
      });
      return;
    }
    void run(() => setLessonStatus(lesson, "completed"), t("today.markedCompleted"));
  };
}
