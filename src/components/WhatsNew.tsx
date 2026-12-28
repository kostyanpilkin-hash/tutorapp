import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useQuery } from "@tanstack/react-query";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { WHATS_NEW } from "@/lib/whatsnew";

// Окно «Что нового»: показывается один раз на версию (настройка
// whatsnew_seen) и по кнопке в разделе «О программе».

export function unseenEntries(currentVersion: string, seen: string | null): typeof WHATS_NEW {
  // Показываем записи от текущей версии вниз до уже просмотренной —
  // тем, кто пропустил несколько версий, видна вся цепочка.
  const idx = seen ? WHATS_NEW.findIndex((e) => e.version === seen) : -1;
  const upto = idx === -1 ? WHATS_NEW.length : idx;
  return WHATS_NEW.slice(0, upto).filter((e) => e.version <= currentVersion || e.version === WHATS_NEW[0]?.version);
}

export function WhatsNewDialog({
  open,
  version,
  seenVersion,
  onClose,
}: {
  open: boolean;
  version: string;
  seenVersion: string | null;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const lang = (i18n.language?.startsWith("be") ? "be" : i18n.language?.startsWith("en") ? "en" : "ru") as
    | "ru"
    | "en"
    | "be";
  const entries = unseenEntries(version, seenVersion);
  if (entries.length === 0) return null;
  return (
    <Dialog open={open} onOpenChange={(v) => !v && onClose()}>
      <DialogContent className="max-h-[80vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{t("whatsnew.title", { version: entries[0].version })}</DialogTitle>
        </DialogHeader>
        {entries.map((e) => (
          <ul key={e.version} className="list-disc space-y-2 pl-5 text-sm">
            {e.items[lang].map((item, i) => (
              <li key={i}>{item}</li>
            ))}
          </ul>
        ))}
        <div className="flex justify-end">
          <Button onClick={onClose}>{t("whatsnew.gotIt")}</Button>
        </div>
      </DialogContent>
    </Dialog>
  );
}

// Самодостаточные врата: узнаёт версию приложения и пометку просмотра,
// открывает окно один раз на версию, при закрытии пишет whatsnew_seen.
export function WhatsNewGate({ loaded }: { loaded: boolean }) {
  const [dismissed, setDismissed] = useState(false);
  const appInfo = useQuery({ queryKey: ["app-info"], queryFn: () => api.appInfo(), enabled: loaded });
  const settings = useQuery({ queryKey: keys.settings(), queryFn: () => api.getSettings(), enabled: loaded });
  const version = appInfo.data?.version;
  if (!version || dismissed) return null;
  const seen = settings.data?.whatsnew_seen ?? null;
  if (unseenEntries(version, seen).length === 0) return null;
  const close = () => {
    setDismissed(true);
    void api.setSetting("whatsnew_seen", version);
  };
  return <WhatsNewDialog open version={version} seenVersion={seen} onClose={close} />;
}
