import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation } from "@tanstack/react-query";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { api } from "@/lib/api";
import { invalidateAppData } from "@/lib/queryKeys";
import { useQueryClient } from "@tanstack/react-query";
import type { Homework } from "@/types/generated";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  studentId: string;
  /** informational occ-id of the lesson this homework is assigned from */
  lessonKey?: string;
  existing?: Homework | null;
}

export function HomeworkFormDialog({ open, onOpenChange, studentId, lessonKey, existing }: Props) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [text, setText] = useState("");
  const [due, setDue] = useState("");
  const [noDue, setNoDue] = useState(false);

  useEffect(() => {
    if (!open) return;
    setText(existing?.text ?? "");
    setDue(existing?.dueAt ?? "");
    setNoDue(existing ? existing.dueAt == null : false);
    if (!existing) {
      void api.homeworkDueSuggestion(studentId).then((suggestion) => {
        setDue((current) => (current === "" ? suggestion : current));
      }).catch(() => {});
    }
  }, [open, existing, studentId]);

  const save = useMutation({
    mutationFn: async () => {
      const dueAt = noDue || due === "" ? null : due;
      if (existing) {
        await api.homeworkUpdate(existing.id, text, dueAt);
      } else {
        await api.homeworkCreate({ studentId, text, dueAt, lessonKey: lessonKey ?? null });
      }
    },
    onSuccess: async () => {
      await invalidateAppData(queryClient);
      onOpenChange(false);
    },
  });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{existing ? t("homework.edit") : t("homework.add")}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3">
          <div className="space-y-1.5">
            <Label htmlFor="hw-text">{t("homework.textLabel")}</Label>
            <textarea
              id="hw-text"
              value={text}
              onChange={(e) => setText(e.target.value)}
              placeholder={t("homework.textPlaceholder")}
              rows={4}
              className="flex w-full rounded-[var(--input-radius)] border border-border bg-card px-3 py-2 text-sm shadow-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
          </div>
          <div className="flex items-end gap-3">
            <div className="space-y-1.5">
              <Label htmlFor="hw-due">{t("homework.dueLabel")}</Label>
              <Input
                id="hw-due"
                type="date"
                value={due}
                disabled={noDue}
                onChange={(e) => setDue(e.target.value)}
                className="w-40"
              />
            </div>
            <label className="flex h-9 items-center gap-2 text-sm">
              <input
                type="checkbox"
                checked={noDue}
                onChange={(e) => setNoDue(e.target.checked)}
                className="h-4 w-4"
              />
              {t("homework.noDue")}
            </label>
          </div>
          <div className="flex justify-end gap-2 pt-1">
            <Button variant="ghost" onClick={() => onOpenChange(false)}>
              {t("common.cancel")}
            </Button>
            <Button disabled={text.trim() === "" || save.isPending} onClick={() => save.mutate()}>
              {t("common.save")}
            </Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
