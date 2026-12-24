import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api, type OverwriteEntry } from "@/lib/api";
import { deleteVsRowLines, diffSides, parseSide } from "@/lib/overwrites";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

// Экспериментальный экран обмена между устройствами (флаг cloud_ui).
// Нарочито ручной и технический: красивый интерфейс — задача следующего этапа,
// здесь важно видеть механику честно: адрес хоста, статус, перезаписи целиком.

function useSyncStatus() {
  return useQuery({
    queryKey: ["sync-status"],
    queryFn: () => api.syncStatus(),
    refetchInterval: 10_000,
  });
}

function useOverwrites() {
  return useQuery({
    queryKey: ["sync-overwrites"],
    queryFn: () => api.listOverwrites(),
    refetchInterval: 10_000,
  });
}

function OverwriteCard({ entry, onRestored }: { entry: OverwriteEntry; onRestored: () => void }) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const loser = parseSide(entry.loser_json);
  const winner = parseSide(entry.winner_json);
  const lines = diffSides(loser, winner);
  // удаление против строки: полей победителя/проигравшей попарно нет,
  // показываем снимок строки с прочерками на месте удаления
  const deleteVsRow = lines.length > 0 ? [] : deleteVsRowLines(loser, winner);

  const restore = async () => {
    if (!window.confirm(t("settings.syncRestoreConfirm"))) return;
    setBusy(true);
    try {
      await api.restoreOverwrite(entry.id);
      onRestored();
    } finally {
      setBusy(false);
    }
  };

  const sideLabel = (side: ReturnType<typeof parseSide>) =>
    side.kind === "delete" ? t("settings.syncDeleted", { version: side.version }) : null;

  return (
    <div className={cn("rounded-lg border p-3 space-y-2", entry.seen ? "border-border" : "border-amber-500/50 bg-amber-500/5")}>
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <span className="font-mono font-medium text-foreground">{entry.table_name}</span>
        <span className="font-mono opacity-70">{entry.row_id.slice(0, 8)}…</span>
        <span className="ml-auto">{new Date(entry.created_at).toLocaleString()}</span>
      </div>

      {(loser.kind === "delete" || winner.kind === "delete") && (
        <div className="grid grid-cols-2 gap-2 text-xs">
          <div>
            <p className="mb-1 font-medium text-red-500">{t("settings.syncLoser")}</p>
            {sideLabel(loser) ?? (
              <p className="text-muted-foreground">{t("settings.syncIsRow")}</p>
            )}
          </div>
          <div>
            <p className="mb-1 font-medium text-emerald-500">{t("settings.syncWinner")}</p>
            {sideLabel(winner) ?? (
              <p className="text-muted-foreground">{t("settings.syncIsRow")}</p>
            )}
          </div>
        </div>
      )}

      {deleteVsRow.length > 0 && (
        <table className="w-full text-xs">
          <thead>
            <tr className="text-left text-muted-foreground">
              <th className="w-1/4 pb-1 font-medium">{t("settings.syncField")}</th>
              <th className="w-[37.5%] pb-1 font-medium text-red-500">{t("settings.syncLoser")}</th>
              <th className="w-[37.5%] pb-1 font-medium text-emerald-500">{t("settings.syncWinner")}</th>
            </tr>
          </thead>
          <tbody>
            {deleteVsRow.map((l) => (
              <tr key={l.field}>
                <td className="py-0.5 pr-2 text-muted-foreground">{l.field}</td>
                <td className="py-0.5 pr-2 break-all">{l.loser}</td>
                <td className="py-0.5 break-all">{l.winner}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      {lines.length > 0 && (
        <table className="w-full text-xs">
          <thead>
            <tr className="text-left text-muted-foreground">
              <th className="w-1/4 pb-1 font-medium">{t("settings.syncField")}</th>
              <th className="w-[37.5%] pb-1 font-medium text-red-500">{t("settings.syncLoser")}</th>
              <th className="w-[37.5%] pb-1 font-medium text-emerald-500">{t("settings.syncWinner")}</th>
            </tr>
          </thead>
          <tbody>
            {lines.map((l) => (
              <tr key={l.field} className={cn(l.differs && "font-medium")}>
                <td className="py-0.5 pr-2 text-muted-foreground">{l.field}</td>
                <td className={cn("py-0.5 pr-2 break-all", l.differs && "bg-red-500/10 text-red-600 dark:text-red-400")}>
                  {l.loser}
                </td>
                <td className={cn("py-0.5 break-all", l.differs && "bg-emerald-500/10 text-emerald-600 dark:text-emerald-400")}>
                  {l.winner}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <div className="flex justify-end">
        <Button variant="outline" size="sm" disabled={busy} onClick={() => void restore()}>
          {t("settings.syncRestore")}
        </Button>
      </div>
    </div>
  );
}

export function SyncSettings() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const status = useSyncStatus();
  const overwrites = useOverwrites();
  const [hostDraft, setHostDraft] = useState("");
  const [touched, setTouched] = useState(false);
  const [syncing, setSyncing] = useState(false);

  useEffect(() => {
    if (!touched && status.data?.host_url) setHostDraft(status.data.host_url);
  }, [status.data?.host_url, touched]);

  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: ["sync-status"] });
    void queryClient.invalidateQueries({ queryKey: ["sync-overwrites"] });
  };

  const saveHost = async () => {
    await api.setSyncHost(hostDraft.trim());
    setTouched(false);
    refresh();
  };

  const disable = async () => {
    if (!window.confirm(t("settings.syncDisableConfirm"))) return;
    await api.disableSync();
    setHostDraft("");
    setTouched(false);
    refresh();
  };

  const syncNow = async () => {
    setSyncing(true);
    try {
      await api.syncNow();
    } finally {
      setSyncing(false);
      refresh();
    }
  };

  const markSeen = async () => {
    await api.markOverwritesSeen();
    refresh();
  };

  const s = status.data;
  const entries = overwrites.data ?? [];
  const unseen = entries.filter((e) => !e.seen).length;

  return (
    <>
      <div className="rounded-lg border border-border p-3 space-y-2">
        <div className="flex items-center gap-2">
          <Label>{t("settings.syncTitle")}</Label>
          <span
            className={cn(
              "ml-auto inline-flex items-center gap-1.5 text-xs",
              s?.enabled ? "text-emerald-500" : "text-muted-foreground",
            )}
          >
            <span
              className={cn(
                "h-2 w-2 rounded-full",
                s?.enabled ? "bg-emerald-500" : "bg-muted-foreground/40",
              )}
            />
            {s?.enabled ? t("settings.syncStatusOn") : t("settings.syncStatusOff")}
          </span>
        </div>
        <p className="text-xs text-muted-foreground">{t("settings.syncHint")}</p>
        {s?.last_sync_error && (
          <p className="rounded bg-red-500/10 px-2 py-1.5 text-xs text-red-500">{s.last_sync_error}</p>
        )}
        <div className="flex gap-2">
          <Input
            placeholder="http://192.168.1.10:4571"
            value={hostDraft}
            onChange={(e) => {
              setHostDraft(e.target.value);
              setTouched(true);
            }}
          />
          <Button
            variant="outline"
            disabled={!hostDraft.trim() || (s?.host_url === hostDraft.trim() && s.enabled)}
            onClick={() => void saveHost()}
          >
            {t("settings.syncConnect")}
          </Button>
        </div>
        <div className="flex items-center gap-2 text-xs text-muted-foreground">
          <span>
            {s?.last_sync_at
              ? t("settings.syncLastAt", { at: new Date(s.last_sync_at).toLocaleString() })
              : t("settings.syncNever")}
          </span>
          <span className="ml-auto flex gap-2">
            {s?.enabled && (
              <Button variant="ghost" size="sm" disabled={syncing} onClick={() => void syncNow()}>
                {syncing ? t("settings.syncRunning") : t("settings.syncNow")}
              </Button>
            )}
            {s?.enabled && (
              <Button variant="ghost" size="sm" onClick={() => void disable()}>
                {t("settings.syncDisable")}
              </Button>
            )}
          </span>
        </div>
        {s?.device_id && (
          <p className="font-mono text-[10px] text-muted-foreground/60">
            {t("settings.syncDevice")}: {s.device_id.slice(0, 8)}
          </p>
        )}
      </div>

      {s?.enabled && (
        <div className="rounded-lg border border-border p-3 space-y-2">
          <div className="flex items-center gap-2">
            <Label>{t("settings.syncOverwrites")}</Label>
            {unseen > 0 && (
              <span className="rounded-full bg-amber-500/15 px-2 py-0.5 text-xs text-amber-600 dark:text-amber-400">
                {t("settings.syncUnseen", { count: unseen })}
              </span>
            )}
            {entries.length > 0 && unseen > 0 && (
              <Button variant="ghost" size="sm" className="ml-auto" onClick={() => void markSeen()}>
                {t("settings.syncMarkSeen")}
              </Button>
            )}
          </div>
          <p className="text-xs text-muted-foreground">{t("settings.syncOverwritesHint")}</p>
          {entries.length === 0 ? (
            <p className="py-2 text-center text-xs text-muted-foreground">{t("settings.syncEmpty")}</p>
          ) : (
            <div className="space-y-2">
              {entries.map((e) => (
                <OverwriteCard key={e.id} entry={e} onRestored={refresh} />
              ))}
            </div>
          )}
        </div>
      )}
    </>
  );
}
