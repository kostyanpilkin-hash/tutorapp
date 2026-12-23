import { useTranslation } from "react-i18next";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { BellRing } from "lucide-react";
import { api } from "@/lib/api";
import { invalidateAppData } from "@/lib/queryKeys";
import { studentToInput, type Student } from "@/types/student";
import { useToastStore } from "@/stores/toastStore";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Input } from "@/components/ui/input";

const MODES = ["off", "manual", "after_lesson", "weekly", "monthly"] as const;

/**
 * «Напоминания об оплате» блок of the student card: the rule and its
 * parameters. Recipient is fixed to «me in the bot» in T1 — student/parent
 * arrive with the student-bot roles, the rows show it honestly.
 * Saves inline through the full student input, so the audit trail in
 * student_settings_log picks the change up like any other field edit.
 */
export function PaymentRuleBlock({ student }: { student: Student }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const toast = useToastStore.getState();

  const save = useMutation({
    mutationFn: (patch: Partial<Pick<Student, "paymentReminderMode" | "reminderAfterHours" | "reminderWeekday" | "reminderMonthDay">>) => {
      const input = {
        ...studentToInput(student),
        paymentReminderMode: patch.paymentReminderMode ?? student.paymentReminderMode,
        reminderAfterHours: patch.reminderAfterHours ?? student.reminderAfterHours,
        reminderWeekday: patch.reminderWeekday === undefined ? student.reminderWeekday : patch.reminderWeekday,
        reminderMonthDay: patch.reminderMonthDay === undefined ? student.reminderMonthDay : patch.reminderMonthDay,
      };
      return api.updateStudent(student.id, input);
    },
    onSuccess: () => void invalidateAppData(queryClient),
    onError: (e) => toast.error((e as Error).message),
  });

  const mode = student.paymentReminderMode || "manual";

  return (
    <div>
      <h4 className="mb-2 flex items-center gap-1.5 font-medium">
        <BellRing className="h-4 w-4 text-muted-foreground" />
        {t("payremind.title")}
      </h4>
      <div className="space-y-2 rounded-lg bg-muted/40 p-3">
        <div className="flex items-center gap-2">
          <span className="text-sm text-muted-foreground">{t("payremind.modeLabel")}</span>
          <Select value={mode} onValueChange={(v) => save.mutate({ paymentReminderMode: v })} disabled={save.isPending}>
            <SelectTrigger className="h-8 w-44"><SelectValue /></SelectTrigger>
            <SelectContent>
              {MODES.map((m) => (
                <SelectItem key={m} value={m}>{t(`payremind.mode.${m}`)}</SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        {mode === "after_lesson" && (
          <div className="flex items-center gap-2">
            <span className="text-sm text-muted-foreground">{t("payremind.afterHoursLabel")}</span>
            <Input
              type="number"
              min={0}
              max={720}
              className="h-8 w-20"
              value={student.reminderAfterHours}
              onChange={(e) => {
                const v = Number(e.target.value);
                if (Number.isFinite(v) && v >= 0 && v <= 720) save.mutate({ reminderAfterHours: v });
              }}
              disabled={save.isPending}
            />
          </div>
        )}

        {mode === "weekly" && (
          <div className="flex items-center gap-2">
            <span className="text-sm text-muted-foreground">{t("payremind.weekdayLabel")}</span>
            <Select
              value={String(student.reminderWeekday ?? 5)}
              onValueChange={(v) => save.mutate({ reminderWeekday: Number(v) })}
              disabled={save.isPending}
            >
              <SelectTrigger className="h-8 w-40"><SelectValue /></SelectTrigger>
              <SelectContent>
                {[1, 2, 3, 4, 5, 6, 7].map((d) => (
                  <SelectItem key={d} value={String(d)}>{t(`payremind.weekdaysFull.${d}`)}</SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}

        {mode === "monthly" && (
          <div className="flex items-center gap-2">
            <span className="text-sm text-muted-foreground">{t("payremind.monthDayLabel")}</span>
            <Input
              type="number"
              min={1}
              max={31}
              className="h-8 w-20"
              value={student.reminderMonthDay ?? 1}
              onChange={(e) => {
                const v = Number(e.target.value);
                if (Number.isInteger(v) && v >= 1 && v <= 31) save.mutate({ reminderMonthDay: v });
              }}
              disabled={save.isPending}
            />
          </div>
        )}

        <div className="flex items-center gap-2 pt-1 text-sm">
          <span className="text-muted-foreground">{t("payremind.recipientLabel")}</span>
          <span className="rounded-full bg-primary/15 px-2 py-0.5 text-xs">{t("payremind.recipientMe")}</span>
          <span
            className="rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground"
            title={t("payremind.recipientAfterBot")}
          >
            {t("payremind.recipientStudent")}
          </span>
          <span
            className="rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground"
            title={t("payremind.recipientAfterBot")}
          >
            {t("payremind.recipientParent")}
          </span>
        </div>
      </div>
    </div>
  );
}
