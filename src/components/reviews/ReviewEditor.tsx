import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { MOODS, VISIBILITIES, reviewIsEmpty, type Visibility } from "@/lib/review-utils";
import { cn } from "@/lib/utils";
import type { LessonReview } from "@/types/generated";

interface Props {
  lessonRowId: string;
  lessonDate: string;
  studentId: string;
  existing?: LessonReview | null;
  /** called after a successful save so hosts can collapse the editor */
  onSaved?: () => void;
  onCancel?: () => void;
}

/**
 * Inline review editor: mood chips, quick-phrase chips from the user's own
 * list, free text and the visibility flag. At least one of the three content
 * fields must be filled — the backend enforces the same rule.
 */
export function ReviewEditor({ lessonRowId, lessonDate, studentId, existing, onSaved, onCancel }: Props) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [mood, setMood] = useState<string | null>(null);
  const [phrase, setPhrase] = useState<string | null>(null);
  const [text, setText] = useState("");
  const [visibility, setVisibility] = useState<Visibility>("all");

  useEffect(() => {
    setMood(existing?.mood ?? null);
    setPhrase(existing?.phrase ?? null);
    setText(existing?.text ?? "");
    setVisibility((existing?.visibility as Visibility) ?? "all");
  }, [existing]);

  const phrasesQuery = useQuery({
    queryKey: keys.reviews.phrases(),
    queryFn: () => api.reviewPhrasesGet(),
  });
  const phrases = phrasesQuery.data ?? [];

  const save = useMutation({
    mutationFn: () =>
      api.reviewUpsert({
        lessonId: lessonRowId,
        lessonDate,
        studentId,
        mood,
        phrase: phrase?.trim() ? phrase : null,
        text: text.trim() ? text : null,
        visibility,
      }),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["reviews"] });
      onSaved?.();
    },
  });

  const empty = reviewIsEmpty(mood, phrase, text);

  return (
    <div className="space-y-3 rounded-[var(--input-radius)] border border-border bg-card/50 p-3">
      <div className="space-y-1.5">
        <Label>{t("reviews.moodLabel")}</Label>
        <div className="flex flex-wrap gap-1.5">
          {MOODS.map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMood((cur) => (cur === m ? null : m))}
              className={cn(
                "rounded-full border px-2.5 py-1 text-sm transition-colors",
                mood === m
                  ? "border-primary bg-primary/15 text-foreground"
                  : "border-border bg-card text-muted-foreground hover:text-foreground",
              )}
            >
              {t(`reviews.mood.${m}`)}
            </button>
          ))}
        </div>
      </div>

      {phrases.length > 0 && (
        <div className="space-y-1.5">
          <Label>{t("reviews.phraseLabel")}</Label>
          <div className="flex flex-wrap gap-1.5">
            {phrases.map((p) => (
              <button
                key={p}
                type="button"
                onClick={() => setPhrase((cur) => (cur === p ? null : p))}
                className={cn(
                  "rounded-full border px-2.5 py-1 text-xs transition-colors",
                  phrase === p
                    ? "border-primary bg-primary/15 text-foreground"
                    : "border-border bg-card text-muted-foreground hover:text-foreground",
                )}
              >
                {p}
              </button>
            ))}
          </div>
        </div>
      )}

      <div className="space-y-1.5">
        <Label>{t("reviews.textLabel")}</Label>
        <textarea
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder={t("reviews.textPlaceholder")}
          rows={3}
          className="flex w-full rounded-[var(--input-radius)] border border-border bg-card px-3 py-2 text-sm shadow-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        />
      </div>

      <div className="space-y-1.5">
        <Label>{t("reviews.visibilityLabel")}</Label>
        <div className="flex flex-wrap gap-1.5">
          {VISIBILITIES.map((v) => (
            <button
              key={v}
              type="button"
              onClick={() => setVisibility(v)}
              className={cn(
                "rounded-full border px-2.5 py-1 text-sm transition-colors",
                visibility === v
                  ? "border-primary bg-primary/15 text-foreground"
                  : "border-border bg-card text-muted-foreground hover:text-foreground",
              )}
            >
              {t(`reviews.vis.${v}`)}
            </button>
          ))}
        </div>
      </div>

      {save.isError && <p className="text-sm text-red-600 dark:text-red-400">{(save.error as Error).message}</p>}

      <div className="flex justify-end gap-2">
        {onCancel && (
          <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
            {t("common.cancel")}
          </Button>
        )}
        <Button type="button" size="sm" disabled={empty || save.isPending} onClick={() => save.mutate()}>
          {t("common.save")}
        </Button>
      </div>
    </div>
  );
}
