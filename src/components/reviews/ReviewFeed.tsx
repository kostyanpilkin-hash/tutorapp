import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, MessageSquareText } from "lucide-react";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { cn } from "@/lib/utils";
import { ReviewCard } from "./ReviewSection";
import { ReviewEditor } from "./ReviewEditor";
import type { LessonReview } from "@/types/generated";

function formatLessonDate(iso: string): string {
  const [y, m, d] = iso.split("-");
  return `${d}.${m}.${y}`;
}

/**
 * Collapsible review history in the student card, newest first.
 * Editing reuses the inline editor — the review itself carries the
 * (lesson row, date) identity, no lesson object needed.
 */
export function ReviewFeed({ studentId }: { studentId: string }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [expandedText, setExpandedText] = useState<string | null>(null);
  const [editingId, setEditingId] = useState<string | null>(null);

  const reviewsQuery = useQuery({
    queryKey: keys.reviews.student(studentId),
    queryFn: () => api.reviewList(studentId),
  });
  const reviews = reviewsQuery.data ?? [];

  const remove = useMutation({
    mutationFn: (id: string) => api.reviewDelete(id),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["reviews"] });
    },
  });

  if (reviews.length === 0) return null;

  return (
    <div>
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="mb-2 flex w-full items-center justify-between"
      >
        <h4 className="flex items-center gap-1.5 font-medium">
          <MessageSquareText className="h-4 w-4 text-muted-foreground" />
          {t("reviews.title")}
          <span className="text-sm text-muted-foreground">· {reviews.length}</span>
        </h4>
        <ChevronDown className={cn("h-4 w-4 text-muted-foreground transition-transform", open && "rotate-180")} />
      </button>
      {open && (
        <div className="space-y-2">
          {reviews.map((review) =>
            editingId === review.id ? (
              <ReviewEditor
                key={review.id}
                lessonRowId={review.lessonId}
                lessonDate={review.lessonDate}
                studentId={studentId}
                existing={review}
                onSaved={() => setEditingId(null)}
                onCancel={() => setEditingId(null)}
              />
            ) : (
              <FeedItem
                key={review.id}
                review={review}
                expanded={expandedText === review.id}
                onToggleText={() => setExpandedText((cur) => (cur === review.id ? null : review.id))}
                onEdit={() => setEditingId(review.id)}
                onDelete={() => remove.mutate(review.id)}
              />
            ),
          )}
        </div>
      )}
    </div>
  );
}

function FeedItem({
  review,
  expanded,
  onToggleText,
  onEdit,
  onDelete,
}: {
  review: LessonReview;
  expanded: boolean;
  onToggleText: () => void;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const { t } = useTranslation();
  const long = (review.text?.length ?? 0) > 140;
  const shown = !long || expanded ? review.text : `${review.text!.slice(0, 140)}…`;
  return (
    <div className="space-y-1">
      <p className="text-xs text-muted-foreground">{t("reviews.lessonOn", { date: formatLessonDate(review.lessonDate) })}</p>
      <ReviewCard review={{ ...review, text: shown ?? null }} onEdit={onEdit} onDelete={onDelete} />
      {long && (
        <button type="button" onClick={onToggleText} className="text-xs text-primary hover:underline">
          {expanded ? t("reviews.showLess") : t("reviews.showMore")}
        </button>
      )}
    </div>
  );
}
