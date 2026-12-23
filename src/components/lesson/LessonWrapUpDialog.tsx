import { useState } from "react";
import { create } from "zustand";
import { useTranslation } from "react-i18next";
import { useQuery } from "@tanstack/react-query";
import { BookOpenCheck, MessageSquareText, Plus, Wallet } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { wrapUpHwState } from "@/lib/homework-utils";
import { HomeworkFormDialog } from "@/components/homework/HomeworkFormDialog";
import { ReviewStudentList } from "@/components/reviews/ReviewSection";
import { cn } from "@/lib/utils";

export interface WrapUpRequest {
  /** payment section: unpaid billable lesson */
  showPayment: boolean;
  /** homework section: present when set — toggle on, exactly one student, existing lesson */
  studentId?: string;
  /** occ-id for homework assignment and «already assigned» detection */
  lessonKey?: string;
  /** review section: lesson identity + participants (groups included) */
  reviewsCtx?: {
    lessonRowId: string;
    lessonDate: string;
    students: Array<{ studentId: string; name: string }>;
  };
  /** commit: paid is null when the payment section was not shown */
  onConfirm: (paid: boolean | null) => void | Promise<void>;
  onCancel?: () => void;
}

interface WrapUpState {
  req: WrapUpRequest | null;
  open: (req: WrapUpRequest) => void;
  close: () => void;
}

export const useWrapUpStore = create<WrapUpState>((set) => ({
  req: null,
  open: (req) => set({ req }),
  close: () => set({ req: null }),
}));

/** «Спрашивать про домашку при завершении занятия» — on unless explicitly "0". */
export function useWrapupEnabled(): boolean {
  const settingsQuery = useQuery({
    queryKey: keys.settings(),
    queryFn: () => api.getSettings(),
  });
  return settingsQuery.data?.hw_wrapup_enabled !== "0";
}

/**
 * Единый «итог занятия»: вопрос оплаты (если неоплачено) + вопрос домашки
 * (если включён тумблер) одной простынёй. Отвечаешь на что есть, закрываешь разом.
 */
export function LessonWrapUpDialog() {
  const { t } = useTranslation();
  const { req, close } = useWrapUpStore();
  const [paid, setPaid] = useState(false);
  const [hwFormOpen, setHwFormOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const studentId = req?.studentId;
  const homeworkQuery = useQuery({
    queryKey: keys.homework.student(studentId ?? ""),
    queryFn: () => api.homeworkList(studentId!),
    enabled: !!studentId,
  });

  if (!req) return null;

  const assignedHere = (homeworkQuery.data ?? []).some((h) => h.lessonKey === req.lessonKey);
  const hwState = wrapUpHwState(assignedHere);

  const cancel = () => {
    close();
    setPaid(false);
    req.onCancel?.();
  };

  const confirm = async () => {
    setBusy(true);
    try {
      await req.onConfirm(req.showPayment ? paid : null);
      close();
      setPaid(false);
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Dialog open={req != null} onOpenChange={(v) => !v && cancel()}>
        <DialogContent className="max-h-[85vh] max-w-md overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{t("homework.wrapUpTitle")}</DialogTitle>
          </DialogHeader>

          <div className="space-y-4">
            {req.showPayment && (
              <div>
                <p className="mb-1.5 flex items-center gap-1.5 text-sm font-medium">
                  <Wallet className="h-4 w-4 text-muted-foreground" />
                  {t("finance.payment")}
                </p>
                <div className="inline-flex rounded-lg border border-border bg-muted/40 p-0.5">
                  {([false, true] as const).map((v) => (
                    <button
                      key={String(v)}
                      type="button"
                      className={cn(
                        "rounded-md px-3 py-1 text-xs font-medium transition-colors",
                        paid === v
                          ? v
                            ? "bg-green-600 text-white"
                            : "bg-card text-foreground shadow-sm"
                          : "text-muted-foreground hover:text-foreground",
                      )}
                      onClick={() => setPaid(v)}
                    >
                      {t(v ? "finance.paid" : "finance.unpaid")}
                    </button>
                  ))}
                </div>
              </div>
            )}

            {studentId && (
              <div>
                <p className="mb-1.5 flex items-center gap-1.5 text-sm font-medium">
                  <BookOpenCheck className="h-4 w-4 text-muted-foreground" />
                  {hwState === "ask" ? t("homework.wrapUpAsk") : t("homework.wrapUpAssigned")}
                </p>
                <Button size="sm" variant="outline" onClick={() => setHwFormOpen(true)}>
                  <Plus className="mr-1 h-4 w-4" />
                  {hwState === "ask" ? t("homework.wrapUpAssign") : t("homework.wrapUpAddMore")}
                </Button>
              </div>
            )}

            {req.reviewsCtx && (
              <div>
                <p className="mb-1.5 flex items-center gap-1.5 text-sm font-medium">
                  <MessageSquareText className="h-4 w-4 text-muted-foreground" />
                  {t("reviews.sectionLesson")}
                </p>
                <ReviewStudentList
                  lessonRowId={req.reviewsCtx.lessonRowId}
                  lessonDate={req.reviewsCtx.lessonDate}
                  students={req.reviewsCtx.students}
                />
              </div>
            )}

            <div className="flex justify-end gap-2 pt-1">
              <Button variant="ghost" onClick={cancel} disabled={busy}>
                {t("common.cancel")}
              </Button>
              <Button onClick={() => void confirm()} disabled={busy}>
                {t("homework.wrapUpFinish")}
              </Button>
            </div>
          </div>
        </DialogContent>
      </Dialog>

      {studentId && (
        <HomeworkFormDialog
          open={hwFormOpen}
          onOpenChange={setHwFormOpen}
          studentId={studentId}
          lessonKey={req.lessonKey}
        />
      )}
    </>
  );
}
