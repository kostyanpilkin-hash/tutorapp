import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpenCheck, ChevronDown, Pencil, Plus, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api } from "@/lib/api";
import { invalidateAppData, keys } from "@/lib/queryKeys";
import {
  defaultDecision,
  isOverdue,
  splitHomework,
  type HomeworkResult,
} from "@/lib/homework-utils";
import { LinkifiedText } from "@/components/LinkifiedText";
import { HomeworkFormDialog } from "./HomeworkFormDialog";
import type { Homework } from "@/types/generated";

const RESULTS: HomeworkResult[] = ["not_done", "partial", "with_errors", "done"];

function resultBadgeClass(result: string | null): string {
  switch (result) {
    case "done":
      return "bg-green-500/15 text-green-800 dark:text-green-200";
    case "not_done":
      return "bg-red-500/15 text-red-800 dark:text-red-200";
    case "partial":
    case "with_errors":
      return "bg-amber-500/15 text-amber-800 dark:text-amber-200";
    default:
      return "bg-muted text-muted-foreground";
  }
}

function localToday(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

interface SectionProps {
  studentId: string;
  /** informational occ-id of the lesson context (lesson window); creations pick it up */
  lessonKey?: string;
  /** full — student card/lesson window with add/edit/delete; check — cockpit, grading only */
  mode?: "full" | "check";
  /** suppress the built-in header when the host already provides one */
  hideHeader?: boolean;
}

export function HomeworkSection({ studentId, lessonKey, mode = "full", hideHeader = false }: SectionProps) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<Homework | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [checking, setChecking] = useState<{ id: string; result: HomeworkResult | null; carryDate: string } | null>(null);

  const homeworkQuery = useQuery({
    queryKey: keys.homework.student(studentId),
    queryFn: () => api.homeworkList(studentId),
  });

  const refresh = async () => {
    await invalidateAppData(queryClient);
  };

  const deleteMutation = useMutation({
    mutationFn: (id: string) => api.homeworkDelete(id),
    onSuccess: refresh,
  });

  const checkMutation = useMutation({
    mutationFn: ({ id, result, decision, dueAt }: { id: string; result: string; decision: string; dueAt: string | null }) =>
      api.homeworkCheck(id, result, decision, dueAt),
    onSuccess: async () => {
      setChecking(null);
      await refresh();
    },
  });

  const startCheck = (hw: Homework) => {
    setChecking({ id: hw.id, result: null, carryDate: "" });
    void api.homeworkDueSuggestion(studentId).then((suggestion) => {
      setChecking((current) =>
        current && current.id === hw.id && current.carryDate === ""
          ? { ...current, carryDate: suggestion }
          : current,
      );
    }).catch(() => {});
  };

  const list = homeworkQuery.data ?? [];
  const { active, closed } = splitHomework(list);
  const today = localToday();

  const fmtDate = (iso: string) => {
    const [y, m, d] = iso.split("-");
    return `${d}.${m}.${y}`;
  };

  const renderCheckPanel = (hw: Homework) => {
    if (checking?.id !== hw.id) {
      return (
        <Button size="sm" variant="outline" onClick={() => startCheck(hw)}>
          <BookOpenCheck className="mr-1 h-4 w-4" />
          {t("homework.check")}
        </Button>
      );
    }
    const decision = checking.result ? defaultDecision(checking.result) : null;
    return (
      <div className="w-full space-y-2 rounded-lg border border-border bg-muted/30 p-2.5">
        <div className="flex flex-wrap gap-1.5">
          {RESULTS.map((r) => (
            <button
              key={r}
              type="button"
              onClick={() => setChecking({ ...checking, result: r })}
              className={`rounded-full px-2.5 py-1 text-xs font-medium transition-colors ${
                checking.result === r
                  ? resultBadgeClass(r) + " ring-1 ring-current"
                  : "bg-muted text-muted-foreground hover:bg-muted/70"
              }`}
            >
              {t(`homework.result.${r}`)}
            </button>
          ))}
        </div>
        {checking.result && (
          <div className="flex flex-wrap items-end gap-2">
            <Input
              type="date"
              value={checking.carryDate}
              onChange={(e) => setChecking({ ...checking, carryDate: e.target.value })}
              className="h-8 w-36"
            />
            <Button
              size="sm"
              variant={decision === "carry" ? "default" : "outline"}
              disabled={checking.carryDate === "" || checkMutation.isPending}
              onClick={() =>
                checkMutation.mutate({ id: hw.id, result: checking.result!, decision: "carry", dueAt: checking.carryDate })
              }
            >
              {t("homework.carry")}
            </Button>
            <Button
              size="sm"
              variant={decision === "close" ? "default" : "outline"}
              disabled={checkMutation.isPending}
              onClick={() =>
                checkMutation.mutate({ id: hw.id, result: checking.result!, decision: "close", dueAt: null })
              }
            >
              {t("homework.close")}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setChecking(null)}>
              {t("common.cancel")}
            </Button>
          </div>
        )}
      </div>
    );
  };

  const renderActive = (hw: Homework) => (
    <div key={hw.id} className="rounded-lg border border-border bg-card p-3">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0 flex-1 text-sm">
          <LinkifiedText text={hw.text} />
          <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
            <span>{t("homework.assignedAt", { date: fmtDate(hw.assignedAt.slice(0, 10)) })}</span>
            {hw.dueAt ? (
              <span className={isOverdue(hw, today) ? "font-medium text-red-600 dark:text-red-400" : ""}>
                {t("homework.dueLabel")}: {fmtDate(hw.dueAt)}
                {isOverdue(hw, today) && ` · ${t("homework.overdue")}`}
              </span>
            ) : (
              <span>{t("homework.noDue")}</span>
            )}
            {hw.result && (
              <span className={`rounded-full px-2 py-0.5 font-medium ${resultBadgeClass(hw.result)}`}>
                {t("homework.lastResult", { result: t(`homework.result.${hw.result}`) })}
              </span>
            )}
          </div>
        </div>
        {mode === "full" && (
          <div className="flex items-center gap-1">
            <Button
              size="icon"
              variant="ghost"
              className="h-7 w-7"
              title={t("homework.edit")}
              onClick={() => {
                setEditing(hw);
                setFormOpen(true);
              }}
            >
              <Pencil className="h-3.5 w-3.5" />
            </Button>
            <Button
              size="icon"
              variant="ghost"
              className="h-7 w-7"
              title={t("homework.delete")}
              onClick={() => {
                if (window.confirm(t("homework.deleteConfirm"))) {
                  deleteMutation.mutate(hw.id);
                }
              }}
            >
              <Trash2 className="h-3.5 w-3.5" />
            </Button>
          </div>
        )}
      </div>
      <div className="mt-2 flex flex-wrap gap-2">{renderCheckPanel(hw)}</div>
    </div>
  );

  return (
    <div>
      {!hideHeader && (
        <div className="mb-2 flex items-center justify-between">
          <h4 className="flex items-center gap-1.5 font-medium">
            <BookOpenCheck className="h-4 w-4 text-muted-foreground" />
            {t("homework.title")}
          </h4>
          {mode === "full" && (
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setEditing(null);
                setFormOpen(true);
              }}
            >
              <Plus className="mr-1 h-4 w-4" />
              {t("homework.add")}
            </Button>
          )}
        </div>
      )}
      {hideHeader && mode === "full" && (
        <div className="mb-2 flex justify-end">
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              setEditing(null);
              setFormOpen(true);
            }}
          >
            <Plus className="mr-1 h-4 w-4" />
            {t("homework.add")}
          </Button>
        </div>
      )}

      {active.length === 0 && closed.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("homework.empty")}</p>
      ) : (
        <div className="space-y-2">{active.map(renderActive)}</div>
      )}

      {closed.length > 0 && (
        <div className="mt-3">
          <button
            type="button"
            className="flex items-center gap-1.5 text-sm font-medium text-muted-foreground hover:text-foreground"
            onClick={() => setHistoryOpen(!historyOpen)}
          >
            <ChevronDown className={`h-4 w-4 transition-transform ${historyOpen ? "" : "-rotate-90"}`} />
            {t("homework.history")} ({closed.length})
          </button>
          {historyOpen && (
            <div className="mt-2 space-y-1.5">
              {closed.map((hw) => (
                <div key={hw.id} className="flex items-start gap-2 rounded-lg border border-border/60 bg-muted/20 p-2.5 text-sm">
                  <span className={`mt-0.5 shrink-0 rounded-full px-2 py-0.5 text-xs font-medium ${resultBadgeClass(hw.result)}`}>
                    {hw.result ? t(`homework.result.${hw.result}`) : "—"}
                  </span>
                  <div className="min-w-0 flex-1 text-muted-foreground">
                    <LinkifiedText text={hw.text} />
                    {hw.checkedAt && (
                      <div className="mt-0.5 text-xs opacity-70">{fmtDate(hw.checkedAt.slice(0, 10))}</div>
                    )}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {mode === "full" && (
        <HomeworkFormDialog
          open={formOpen}
          onOpenChange={setFormOpen}
          studentId={studentId}
          lessonKey={lessonKey}
          existing={editing}
        />
      )}
    </div>
  );
}
