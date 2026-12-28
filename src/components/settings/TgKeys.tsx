import { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api, type TgChatEntry } from "@/lib/api";
import { Button } from "@/components/ui/button";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";

// Ключи доступа к облачному боту: список привязанных чатов,
// выдача одноразового кода ученику/родителю, отзыв.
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
  const [role, setRole] = useState("student");
  const [studentId, setStudentId] = useState<string>("");
  const [code, setCode] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const nameOf = (sid: string | null) =>
    sid ? (students.data?.find((s) => s.id === sid)?.name ?? sid) : null;

  const issue = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await api.tgChatCode(role, studentId || null);
      setCode(r.code);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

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

      <div className="flex flex-wrap items-center gap-2 pt-1">
        <Select value={role} onValueChange={setRole}>
          <SelectTrigger className="w-32"><SelectValue /></SelectTrigger>
          <SelectContent>
            <SelectItem value="student">{t("settings.tgKeysRoleStudent")}</SelectItem>
            <SelectItem value="parent">{t("settings.tgKeysRoleParent")}</SelectItem>
          </SelectContent>
        </Select>
        <Select value={studentId} onValueChange={setStudentId}>
          <SelectTrigger className="w-44"><SelectValue placeholder={t("settings.tgKeysStudentPh")} /></SelectTrigger>
          <SelectContent>
            {(students.data ?? []).map((s) => (
              <SelectItem key={s.id} value={s.id}>{s.name}</SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Button variant="outline" size="sm" disabled={busy} onClick={() => void issue()}>
          {t("settings.tgKeysIssue")}
        </Button>
      </div>

      {code && (
        <div className="rounded bg-muted px-3 py-2 text-sm">
          {t("settings.tgKeysCode")}
          <span className="ml-2 font-mono text-xl font-bold tracking-widest">{code}</span>
        </div>
      )}
      {error && <p className="text-xs text-red-500">{error}</p>}
    </div>
  );
}
