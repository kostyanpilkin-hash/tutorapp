import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pencil, Plus, Star, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { api } from "@/lib/api";
import { keys } from "@/lib/queryKeys";
import { renderPaymentTemplate } from "@/lib/template-utils";
import { useToastStore } from "@/stores/toastStore";
import type { PaymentTemplate } from "@/types/generated";

/**
 * «Шаблоны» blocks of the settings: payment-reminder templates CRUD with a
 * live preview and the default flag automation uses, plus the quick-phrase
 * list feeding the review editor's chips.
 */
export function PaymentTemplatesSettings() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const toast = useToastStore.getState();
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<PaymentTemplate | null>(null);

  const templatesQuery = useQuery({
    queryKey: keys.paymentTemplates(),
    queryFn: () => api.paymentTemplateList(),
  });
  const templates = templatesQuery.data ?? [];

  const refresh = () => void queryClient.invalidateQueries({ queryKey: keys.paymentTemplates() });

  const remove = useMutation({
    mutationFn: (id: string) => api.paymentTemplateDelete(id),
    onSuccess: refresh,
    onError: (e) => toast.error((e as Error).message),
  });

  const makeDefault = useMutation({
    mutationFn: (id: string) => api.paymentTemplateSetDefault(id),
    onSuccess: refresh,
    onError: (e) => toast.error((e as Error).message),
  });

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between">
        <Label>{t("templates.paymentTitle")}</Label>
        <Button size="sm" variant="outline" onClick={() => { setEditing(null); setEditorOpen(true); }}>
          <Plus className="mr-1 h-4 w-4" />
          {t("templates.addTemplate")}
        </Button>
      </div>
      <p className="text-xs text-muted-foreground">{t("templates.variablesHint")}</p>

      <div className="space-y-2">
        {templates.map((tpl) => (
          <div key={tpl.id} className="rounded-lg border border-border px-3 py-2">
            <div className="flex items-center justify-between gap-2">
              <div className="flex min-w-0 items-center gap-1.5">
                <span className="truncate text-sm font-medium">{tpl.name}</span>
                {tpl.isDefault && (
                  <span className="shrink-0 rounded-full bg-primary/15 px-2 py-0.5 text-xs">{t("templates.isDefault")}</span>
                )}
                {tpl.isSystem && (
                  <span className="shrink-0 rounded-full bg-muted px-2 py-0.5 text-xs text-muted-foreground">{t("templates.system")}</span>
                )}
              </div>
              <div className="flex shrink-0 gap-1">
                {!tpl.isSystem && !tpl.isDefault && (
                  <button type="button" onClick={() => makeDefault.mutate(tpl.id)} className="rounded p-1 text-muted-foreground hover:text-foreground" title={t("templates.makeDefault")}>
                    <Star className="h-3.5 w-3.5" />
                  </button>
                )}
                {!tpl.isSystem && (
                  <button type="button" onClick={() => { setEditing(tpl); setEditorOpen(true); }} className="rounded p-1 text-muted-foreground hover:text-foreground">
                    <Pencil className="h-3.5 w-3.5" />
                  </button>
                )}
                {!tpl.isSystem && !tpl.isDefault && (
                  <button type="button" onClick={() => remove.mutate(tpl.id)} className="rounded p-1 text-muted-foreground hover:text-red-600">
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            </div>
            <p className="mt-1 whitespace-pre-wrap text-xs text-muted-foreground">{tpl.text}</p>
          </div>
        ))}
      </div>

      <TemplateEditor open={editorOpen} onOpenChange={setEditorOpen} existing={editing} onSaved={refresh} />

      <PhrasesBlock />
    </div>
  );
}

function TemplateEditor({
  open,
  onOpenChange,
  existing,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (v: boolean) => void;
  existing: PaymentTemplate | null;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const toast = useToastStore.getState();
  const [name, setName] = useState("");
  const [text, setText] = useState("");

  useEffect(() => {
    if (!open) return;
    setName(existing?.name ?? "");
    setText(existing?.text ?? "");
  }, [open, existing]);

  const save = useMutation({
    mutationFn: () => api.paymentTemplateUpsert({ id: existing?.id ?? null, name, text }),
    onSuccess: () => {
      onSaved();
      onOpenChange(false);
    },
    onError: (e) => toast.error((e as Error).message),
  });

  const preview = renderPaymentTemplate(text || "…", "Иван", "90 BYN", 3);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{t("templates.addTemplate")}</DialogTitle>
        </DialogHeader>
        <div className="space-y-3">
          <div className="space-y-1.5">
            <Label>{t("templates.templateName")}</Label>
            <Input value={name} onChange={(e) => setName(e.target.value)} />
          </div>
          <div className="space-y-1.5">
            <Label>{t("templates.templateText")}</Label>
            <textarea
              value={text}
              onChange={(e) => setText(e.target.value)}
              rows={4}
              className="flex w-full rounded-[var(--input-radius)] border border-border bg-card px-3 py-2 text-sm shadow-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            />
            <p className="text-xs text-muted-foreground">{t("templates.variablesHint")}</p>
          </div>
          <div className="space-y-1 rounded-lg bg-muted/40 p-3">
            <p className="text-xs font-medium text-muted-foreground">{t("templates.preview")}</p>
            <p className="whitespace-pre-wrap text-sm">{preview}</p>
          </div>
          <div className="flex justify-end gap-2">
            <Button variant="ghost" onClick={() => onOpenChange(false)}>{t("common.cancel")}</Button>
            <Button disabled={!name.trim() || !text.trim() || save.isPending} onClick={() => save.mutate()}>{t("common.save")}</Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function PhrasesBlock() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const toast = useToastStore.getState();
  const [newPhrase, setNewPhrase] = useState("");

  const phrasesQuery = useQuery({
    queryKey: keys.reviews.phrases(),
    queryFn: () => api.reviewPhrasesGet(),
  });
  const phrases = phrasesQuery.data ?? [];

  const save = useMutation({
    mutationFn: (list: string[]) => api.reviewPhrasesSet(list),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: keys.reviews.phrases() }),
    onError: (e) => toast.error((e as Error).message),
  });

  const add = () => {
    const p = newPhrase.trim();
    if (!p || phrases.includes(p)) return;
    save.mutate([...phrases, p]);
    setNewPhrase("");
  };

  return (
    <div className="space-y-2 border-t border-border pt-3">
      <Label>{t("templates.phrasesTitle")}</Label>
      <div className="flex flex-wrap gap-1.5">
        {phrases.map((p) => (
          <span key={p} className="flex items-center gap-1 rounded-full bg-muted px-2.5 py-1 text-xs">
            {p}
            <button
              type="button"
              onClick={() => save.mutate(phrases.filter((x) => x !== p))}
              className="text-muted-foreground hover:text-red-600"
              aria-label={t("reviews.delete")}
            >
              ×
            </button>
          </span>
        ))}
      </div>
      <div className="flex gap-2">
        <Input
          value={newPhrase}
          onChange={(e) => setNewPhrase(e.target.value)}
          placeholder={t("templates.phrasePlaceholder")}
          className="h-8"
          onKeyDown={(e) => e.key === "Enter" && add()}
        />
        <Button size="sm" variant="outline" onClick={add} disabled={!newPhrase.trim()}>
          <Plus className="mr-1 h-4 w-4" />
          {t("templates.addPhrase")}
        </Button>
      </div>
    </div>
  );
}
