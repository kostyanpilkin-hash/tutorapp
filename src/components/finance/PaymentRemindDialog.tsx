import { useTranslation } from "react-i18next";
import { create } from "zustand";
import { useQuery } from "@tanstack/react-query";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { useToastStore } from "@/stores/toastStore";

interface RemindState {
  studentId: string | null;
  open: (studentId: string) => void;
  close: () => void;
}

export const useRemindStore = create<RemindState>((set) => ({
  studentId: null,
  open: (studentId) => set({ studentId }),
  close: () => set({ studentId: null }),
}));

/**
 * Entry point for both buttons (student card, debts row menu): zero or one
 * template sends straight away — the picker appears only when there is
 * an actual choice. Errors and success surface as toasts.
 */
export async function remindAboutPayment(studentId: string, t: (key: string) => string): Promise<void> {
  const toast = useToastStore.getState();
  try {
    const templates = await api.paymentTemplateList();
    if (templates.length > 1) {
      useRemindStore.getState().open(studentId);
      return;
    }
    await api.sendPaymentReminder(studentId);
    toast.info(t("payremind.remindSent"));
  } catch {
    // api call() toasts errors itself
  }
}

/** Template picker shown when the tutor keeps several templates. */
export function PaymentRemindDialog() {
  const { t } = useTranslation();
  const { studentId, close } = useRemindStore();
  const toast = useToastStore.getState();

  const templatesQuery = useQuery({
    queryKey: keys.paymentTemplates(),
    queryFn: () => api.paymentTemplateList(),
    enabled: studentId != null,
  });
  const templates = (templatesQuery.data ?? []).slice().sort((a, b) => Number(b.isDefault) - Number(a.isDefault));

  if (!studentId) return null;

  const pick = async (templateId: string) => {
    close();
    try {
      await api.sendPaymentReminder(studentId, templateId);
      toast.info(t("payremind.remindSent"));
    } catch {
      // api call() toasts errors itself
    }
  };

  return (
    <Dialog open={studentId != null} onOpenChange={(v) => !v && close()}>
      <DialogContent className="max-w-sm">
        <DialogHeader>
          <DialogTitle>{t("payremind.pickTemplate")}</DialogTitle>
        </DialogHeader>
        <div className="space-y-2">
          {templates.map((tpl) => (
            <Button key={tpl.id} variant="outline" className="w-full justify-start" onClick={() => void pick(tpl.id)}>
              {tpl.name}
              {tpl.isDefault && <span className="ml-1 text-xs text-muted-foreground">· {t("templates.isDefault")}</span>}
            </Button>
          ))}
        </div>
      </DialogContent>
    </Dialog>
  );
}
