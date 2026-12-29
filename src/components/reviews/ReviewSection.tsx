import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pencil, Plus, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { lessonIdentity } from "@/lib/review-utils";
import { LinkifiedText } from "@/components/LinkifiedText";
import { ReviewEditor } from "./ReviewEditor";
import type { Lesson, LessonReview } from "@/types/generated";

const MOOD_EMOJI: Record<string, string> = {
  fire: "🔥",
  great: "😄",
  good: "🙂",
  ok: "😐",
  tired: "😴",
  hard: "😓",
  down: "😤",
  storm: "🌧️",
};

interface Props {
  lesson: Lesson;
}

/**
 * Reviews of one lesson window: per student either the compact review card
 * or an "add review" entry expanding into the editor. Groups included —
 * reviews are personal by design.
 */
export function ReviewSection({ lesson }: Props) {
  const { lessonRowId, lessonDate } = lessonIdentity(lesson);
  return (
    <ReviewStudentList
      lessonRowId={lessonRowId}
      lessonDate={lessonDate}
      students={lesson.students.map((ls) => ({ studentId: ls.studentId, name: ls.name }))}
    />
  );
}

interface ListProps {
  lessonRowId: string;
  lessonDate: string;
  students: Array<{ studentId: string; name: string }>;
}

export function ReviewStudentList({ lessonRowId, lessonDate, students }: ListProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [editingStudent, setEditingStudent] = useState<string | null>(null);

  const reviewsQuery = useQuery({
    queryKey: keys.reviews.lesson(lessonRowId, lessonDate),
    queryFn: () => api.reviewForLesson(lessonRowId, lessonDate),
  });
  const reviews = reviewsQuery.data ?? [];

  const remove = useMutation({
    mutationFn: (id: string) => api.reviewDelete(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["reviews"] });
    },
  });

  return (
    <div className="space-y-3">
      {students.map((ls) => {
        const review = reviews.find((r) => r.studentId === ls.studentId) ?? null;
        const editing = editingStudent === ls.studentId;
        return (
          <div key={ls.studentId} className="space-y-1.5">
            {students.length > 1 && <p className="text-sm font-medium">{ls.name}</p>}
            {editing ? (
              <ReviewEditor
                lessonRowId={lessonRowId}
                lessonDate={lessonDate}
                studentId={ls.studentId}
                existing={review}
                onSaved={() => setEditingStudent(null)}
                onCancel={() => setEditingStudent(null)}
              />
            ) : review ? (
              <ReviewCard review={review} onEdit={() => setEditingStudent(ls.studentId)} onDelete={() => remove.mutate(review.id)} />
            ) : (
              <Button type="button" size="sm" variant="outline" onClick={() => setEditingStudent(ls.studentId)}>
                <Plus className="mr-1 h-4 w-4" />
                {t("reviews.add")}
              </Button>
            )}
          </div>
        );
      })}
    </div>
  );
}

export function ReviewCard({ review, onEdit, onDelete }: { review: LessonReview; onEdit?: () => void; onDelete?: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="space-y-1 rounded-[var(--input-radius)] border border-border bg-card/50 p-3">
      <div className="flex items-start justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 text-sm">
          {review.mood && <span title={t(`reviews.mood.${review.mood}`)}>{MOOD_EMOJI[review.mood] ?? review.mood}</span>}
          {review.phrase && (
            <span className="rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground">{review.phrase}</span>
          )}
          {review.visibility !== "all" && (
            <span className="text-xs text-muted-foreground">· {t(`reviews.vis.${review.visibility}`)}</span>
          )}
        </div>
        {(onEdit || onDelete) && (
          <div className="flex shrink-0 gap-1">
            {onEdit && (
              <button type="button" onClick={onEdit} className="rounded p-1 text-muted-foreground hover:text-foreground" aria-label={t("reviews.edit")}>
                <Pencil className="h-3.5 w-3.5" />
              </button>
            )}
            {onDelete && (
              <button
                type="button"
                onClick={() => {
                  if (window.confirm(t("reviews.deleteConfirm"))) onDelete();
                }}
                className="rounded p-1 text-muted-foreground hover:text-red-600"
                aria-label={t("reviews.delete")}
              >
                <Trash2 className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        )}
      </div>
      {review.text && <LinkifiedText text={review.text} className="whitespace-pre-wrap text-sm" />}
    </div>
  );
}
