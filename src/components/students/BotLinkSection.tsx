import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useToastStore } from "@/stores/toastStore";
import { useShallow } from "zustand/react/shallow";
import { api } from "@/lib/api";
import type { FamilyBotCfg } from "@/types/generated";
import { familyChat, inviteText } from "@/lib/bot-link";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Bot, Copy, Send } from "lucide-react";

// Блок «Бот» в карточке ученика: приглашение ученика и родителя
// одноразовым кодом/диплинком, статусы привязки и семейные настройки —
// напоминания (чипы), уведомления об изменениях и об оплате.
// Работает только при живом облаке; без него показывает тихую подсказку.

const OFFSETS: { key: string; mins: number }[] = [
  { key: "botLink.off24", mins: 1440 },
  { key: "botLink.off2", mins: 120 },
  { key: "botLink.off1", mins: 60 },
  { key: "botLink.off15", mins: 15 },
];

export function BotLinkSection({ studentId }: { studentId: string }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const chats = useQuery({ queryKey: ["tg-chats"], queryFn: () => api.tgChats(), retry: false });
  const status = useQuery({ queryKey: ["tg-status"], queryFn: () => api.tgStatus(), retry: false });
  const cfg = useQuery({
    queryKey: ["family-cfg", studentId],
    queryFn: () => api.familyBotGet(studentId),
  });
  const toast = useToastStore(
    useShallow((s) => ({ success: s.success })),
  );
  const [invite, setInvite] = useState<{ role: string; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  if (chats.isError) {
    return null; // облако не настроено — блока нет, как и в TgKeys
  }

  const linked = (role: string) => familyChat(chats.data, studentId, role);

  const issue = async (role: "student" | "parent") => {
    setBusy(true);
    try {
      const r = await api.tgChatCode(role, studentId);
      const text = inviteText(
        t(role === "student" ? "botLink.inviteStudent" : "botLink.inviteParent"),
        r.code,
        status.data?.username,
      );
      setInvite({ role, text });
    } catch {
      // api toasts
    } finally {
      setBusy(false);
    }
  };

  const revoke = async (chatId: number) => {
    setBusy(true);
    try {
      await api.tgChatRevoke(chatId);
      await qc.invalidateQueries({ queryKey: ["tg-chats"] });
      toast.success(t("botLink.revoked"));
    } catch {
      // api toasts
    } finally {
      setBusy(false);
    }
  };

  const saveCfg = async (next: FamilyBotCfg) => {
    try {
      await api.familyBotSet(studentId, next);
      await qc.invalidateQueries({ queryKey: ["family-cfg", studentId] });
    } catch {
      // api toasts
    }
  };

  const toggleOffset = (role: "student" | "parent", mins: number) => {
    const c = cfg.data;
    if (!c) return;
    const field = role === "student" ? "remindStudent" : "remindParent";
    const cur = c[field];
    const next = cur.includes(mins) ? cur.filter((m) => m !== mins) : [...cur, mins].sort((a, b) => b - a);
    void saveCfg({ ...c, [field]: next });
  };

  const copyInvite = async () => {
    if (!invite) return;
    await navigator.clipboard.writeText(invite.text);
    toast.success(t("common.copied"));
  };

  const roleRow = (role: "student" | "parent") => {
    const ch = linked(role);
    const label = t(role === "student" ? "botLink.student" : "botLink.parent");
    const c = cfg.data;
    const remind = role === "student" ? c?.remindStudent : c?.remindParent;
    const notify = role === "student" ? c?.notifyChangesStudent : c?.notifyChangesParent;
    const notifyField = role === "student" ? "notifyChangesStudent" : "notifyChangesParent";
    return (
      <div key={role} className="rounded-lg border border-border p-3 space-y-2.5">
        <div className="flex items-center gap-2 text-sm">
          <span className="font-medium">{label}</span>
          {ch ? (
            <>
              <span className="text-xs text-emerald-600 dark:text-emerald-400">
                {t("botLink.connected")}
              </span>
              <Button
                variant="ghost"
                size="sm"
                className="ml-auto h-7"
                disabled={busy}
                onClick={() => void revoke(ch.chat_id)}
              >
                {t("botLink.revoke")}
              </Button>
            </>
          ) : (
            <Button
              variant="outline"
              size="sm"
              className="ml-auto h-7 gap-1.5"
              disabled={busy || !chats.data}
              onClick={() => void issue(role)}
            >
              <Send className="h-3.5 w-3.5" />
              {t(role === "student" ? "botLink.inviteStudentBtn" : "botLink.inviteParentBtn")}
            </Button>
          )}
        </div>

        {ch && c && (
          <>
            <div>
              <p className="mb-1 text-xs text-muted-foreground">{t("botLink.reminders")}</p>
              <div className="flex flex-wrap gap-1.5">
                {OFFSETS.map((o) => {
                  const on = remind?.includes(o.mins) ?? false;
                  return (
                    <button
                      key={o.mins}
                      type="button"
                      onClick={() => toggleOffset(role, o.mins)}
                      className={`rounded-full border px-2.5 py-1 text-xs transition-colors ${
                        on
                          ? "border-primary bg-primary/10 text-foreground"
                          : "border-border text-muted-foreground hover:border-primary/50"
                      }`}
                    >
                      {t(o.key)}
                    </button>
                  );
                })}
              </div>
              {(!remind || remind.length === 0) && (
                <p className="mt-1 text-xs text-muted-foreground">{t("botLink.remindersOff")}</p>
              )}
            </div>
            <label className="flex items-center gap-2 text-xs text-muted-foreground">
              <Switch
                checked={notify ?? true}
                onCheckedChange={(v) => void saveCfg({ ...c, [notifyField]: v })}
              />
              {t("botLink.notifyChanges")}
            </label>
            {role === "parent" && (
              <label className="flex items-center gap-2 text-xs text-muted-foreground">
                <Switch
                  checked={c.payremindToParent}
                  onCheckedChange={(v) => void saveCfg({ ...c, payremindToParent: v })}
                />
                {t("botLink.payRemind")}
              </label>
            )}
          </>
        )}
      </div>
    );
  };

  return (
    <div>
      <h4 className="mb-2 flex items-center gap-1.5 font-medium">
        <Bot className="h-4 w-4 text-muted-foreground" />
        {t("botLink.title")}
      </h4>
      <div className="space-y-2">
        {roleRow("student")}
        {roleRow("parent")}
      </div>

      <Dialog open={invite !== null} onOpenChange={(o) => !o && setInvite(null)}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>
              {t(invite?.role === "student" ? "botLink.inviteStudentTitle" : "botLink.inviteParentTitle")}
            </DialogTitle>
          </DialogHeader>
          <p className="whitespace-pre-wrap rounded-lg bg-muted/40 p-3 text-sm">{invite?.text}</p>
          <div className="flex justify-end">
            <Button size="sm" className="gap-1.5" onClick={() => void copyInvite()}>
              <Copy className="h-3.5 w-3.5" />
              {t("common.copy")}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}
