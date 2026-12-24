import { create } from "zustand";
import { useTranslation } from "react-i18next";
import { useQuery } from "@tanstack/react-query";
import { BookOpenCheck, NotebookText, User } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { api } from "@/lib/api";
import { invalidateAppData, keys } from "@/lib/queryKeys";
import { queryClient } from "@/lib/queryClient";
import { HomeworkSection } from "@/components/homework/HomeworkSection";
import { LinkifiedText } from "@/components/LinkifiedText";
import type { Lesson } from "@/types/lesson";

interface CockpitState {
  lesson: Lesson | null;
  open: (lesson: Lesson) => void;
  close: () => void;
}

export const useCockpitStore = create<CockpitState>((set) => ({
  lesson: null,
  open: (lesson) => set({ lesson }),
  close: () => set({ lesson: null }),
}));

/**
 * Открытие кабины — единственная точка записи факта старта: бэкенд хранит
 * первый `started_at` и не даёт «начать» одно занятие повторно. Запись не
 * блокирует окно: даже при ошибке сети кабина открывается.
 */
export function openLessonCockpit(lesson: Lesson) {
  void api
    .startLesson(lesson.id, lesson.recurrenceInstanceDate || undefined)
    .then(() => invalidateAppData(queryClient))
    .catch(() => {});
  useCockpitStore.getState().open(lesson);
}

/**
 * «Начать занятие» overlay: homework to check plus the contextual notes
 * (the student's lesson note and the lesson's own note). Writes nothing
 * by itself — only the grading actions inside do.
 */
export function LessonCockpit() {
  const { t } = useTranslation();
  const { lesson, close } = useCockpitStore();

  const studentsQuery = useQuery({
    queryKey: keys.students.all(false),
    queryFn: () => api.getStudents(false),
  });

  if (!lesson) return null;

  const students = studentsQuery.data ?? [];
  const single = lesson.students.length === 1 ? lesson.students[0] : null;
  const student = single ? students.find((s) => s.id === single.studentId) : undefined;
  const isGroup = lesson.students.length > 1;

  return (
    <Dialog open={lesson != null} onOpenChange={(v) => !v && close()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>
            {t("homework.cockpitTitle")} — {lesson.studentName}
          </DialogTitle>
        </DialogHeader>
        <div className="max-h-[70vh] space-y-4 overflow-y-auto pr-1">
          {single && <HomeworkSection studentId={single.studentId} mode="check" />}
          {isGroup && (
            <p className="flex items-center gap-1.5 text-sm text-muted-foreground">
              <BookOpenCheck className="h-4 w-4" />
              {t("homework.groupsInDev")}
            </p>
          )}

          {student?.lessonNote && (
            <div className="rounded-lg bg-muted/40 p-3 text-sm">
              <p className="mb-1 flex items-center gap-1.5 font-medium text-muted-foreground">
                <User className="h-4 w-4" />
                {t("homework.studentNote")}
              </p>
              <LinkifiedText text={student.lessonNote} />
            </div>
          )}

          {lesson.notes && (
            <div className="rounded-lg bg-muted/40 p-3 text-sm">
              <p className="mb-1 flex items-center gap-1.5 font-medium text-muted-foreground">
                <NotebookText className="h-4 w-4" />
                {t("homework.lessonNote")}
              </p>
              <LinkifiedText text={lesson.notes} />
            </div>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}
