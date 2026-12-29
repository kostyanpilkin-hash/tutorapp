import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api, type TgChatEntry } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";

// Обзор привязанных к облачному боту чатов: роль, ученик, отключение.
// Выдача кодов переехала в карточку ученика (блок «Бот»).
// Работает только при настроенном облаке (host_url + device token).

function useStudents() {
  return useQuery({ queryKey: ["students"], queryFn: () => api.getStudents() });
}

function useChats() {
  return useQuery({ queryKey: ["tg-chats"], queryFn: () => api.tgChats(), retry: false });
}

export function TgKeys() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const students = useStudents();
  const chats = useChats();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const nameOf = (sid: string | null) =>
    sid ? (students.data?.find((s) => s.id === sid)?.name ?? sid) : null;

  const revoke = async (chatId: number) => {
    setBusy(true);
    setError(null);
    try {
      await api.tgChatRevoke(chatId);
      await qc.invalidateQueries({ queryKey: ["tg-chats"] });
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  const roleLabel = (r: string) =>
    r === "owner"
      ? t("settings.tgKeysRoleOwner")
      : r === "parent"
        ? t("settings.tgKeysRoleParent")
        : t("settings.tgKeysRoleStudent");

  return (
    <div className="rounded-lg border border-border p-3 space-y-2">
      <Label>{t("settings.tgKeysTitle")}</Label>
      <p className="text-xs text-muted-foreground">{t("settings.tgKeysHint")}</p>

      {chats.isError && (
        <p className="text-xs text-muted-foreground">{t("settings.tgKeysUnavailable")}</p>
      )}

      {chats.data && chats.data.length === 0 && (
        <p className="text-xs text-muted-foreground">{t("settings.tgKeysEmpty")}</p>
      )}

      {chats.data && chats.data.length > 0 && (
        <div className="space-y-1">
          {chats.data.map((ch: TgChatEntry) => (
            <div key={ch.chat_id} className="flex items-center gap-2 text-sm">
              <span className="rounded bg-muted px-1.5 py-0.5 text-xs">{roleLabel(ch.role)}</span>
              {nameOf(ch.student_id) && <span>{nameOf(ch.student_id)}</span>}
              <span className="ml-auto font-mono text-xs text-muted-foreground">{ch.chat_id}</span>
              {ch.role !== "owner" && (
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={busy}
                  onClick={() => void revoke(ch.chat_id)}
                >
                  {t("settings.tgKeysRevoke")}
                </Button>
              )}
            </div>
          ))}
        </div>
      )}

      {error && <p className="text-xs text-red-500">{error}</p>}
    </div>
  );
}
