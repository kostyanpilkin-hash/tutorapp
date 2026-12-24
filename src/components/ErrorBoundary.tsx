import { Component, type ReactNode } from "react";
import { TriangleAlert } from "lucide-react";
import i18n from "@/i18n";
import { Button } from "@/components/ui/button";

interface Props {
  children: ReactNode;
}

interface State {
  failed: boolean;
}

/**
 * Тихая граница ошибок: одна битая строка данных не должна ронять экран
 * целиком. Запасной рендер минимален и не зависит ни от чего, кроме i18n
 * (он загружен к этому моменту наверняка) — хуки тут недоступны, поэтому
 * перевод берётся напрямую из инстанса.
 */
export class ErrorBoundary extends Component<Props, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  componentDidCatch(error: unknown) {
    console.error("ErrorBoundary caught:", error);
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <div className="flex flex-col items-center justify-center gap-3 rounded-lg border border-border bg-card px-6 py-10 text-center">
        <TriangleAlert className="h-8 w-8 text-amber-500" aria-hidden />
        <p className="text-sm text-muted-foreground">{i18n.t("common.something_wrong")}</p>
        <Button variant="outline" size="sm" onClick={() => window.location.reload()}>
          {i18n.t("common.reload")}
        </Button>
      </div>
    );
  }
}
