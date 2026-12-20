import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { AlertTriangle, CheckCircle2, Info, X, XCircle, type LucideIcon } from "lucide-react";

import { cn } from "../../lib/format";

export type ToastTone = "success" | "error" | "info" | "warning";

export interface ToastInput {
  tone?: ToastTone;
  title: string;
  description?: string;
}

interface ToastItem {
  id: number;
  tone: ToastTone;
  title: string;
  description?: string;
}

interface ToastContextValue {
  push: (toast: ToastInput) => void;
}

const ToastContext = createContext<ToastContextValue | null>(null);

const TOAST_META: Record<ToastTone, { icon: LucideIcon; iconClass: string }> = {
  success: { icon: CheckCircle2, iconClass: "text-frost-success" },
  error: { icon: XCircle, iconClass: "text-frost-danger" },
  warning: { icon: AlertTriangle, iconClass: "text-frost-warning" },
  info: { icon: Info, iconClass: "text-sky-300" },
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const remove = useCallback((id: number) => {
    setToasts((previous) => previous.filter((toast) => toast.id !== id));
  }, []);

  const push = useCallback(
    (input: ToastInput) => {
      const id = nextId.current;
      nextId.current += 1;
      const tone = input.tone ?? "info";
      const item: ToastItem = {
        id,
        tone,
        title: input.title,
        description: input.description,
      };
      setToasts((previous) => [...previous.slice(-3), item]);
      if (tone !== "error") {
        window.setTimeout(() => remove(id), 5200);
      }
    },
    [remove],
  );

  const value = useMemo(() => ({ push }), [push]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      {createPortal(
        <div
          className="pointer-events-none fixed right-5 top-5 z-[80] flex w-[min(380px,calc(100vw-40px))] flex-col gap-2.5"
          aria-live="polite"
          aria-atomic="false"
        >
          {toasts.map((toast) => {
            const meta = TOAST_META[toast.tone];
            const Icon = meta.icon;
            return (
              <div
                key={toast.id}
                role={toast.tone === "error" ? "alert" : "status"}
                className="pointer-events-auto flex animate-toast-in items-start gap-3 rounded-2xl border border-slate-800/80 bg-frost-sidebar/95 px-4 py-3.5 shadow-2xl shadow-black/40 backdrop-blur-2xl"
              >
                <Icon
                  className={cn("mt-0.5 h-[18px] w-[18px] shrink-0", meta.iconClass)}
                  strokeWidth={1.9}
                  aria-hidden="true"
                />
                <div className="min-w-0 flex-1">
                  <p className="text-sm font-medium leading-5 text-frost-text">{toast.title}</p>
                  {toast.description ? (
                    <p className="mt-0.5 break-words text-xs leading-relaxed text-frost-muted">
                      {toast.description}
                    </p>
                  ) : null}
                </div>
                <button
                  type="button"
                  onClick={() => remove(toast.id)}
                  className="-mr-1 -mt-0.5 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-frost-muted transition-colors hover:bg-white/[0.05] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  aria-label="Закрыть уведомление"
                >
                  <X className="h-3.5 w-3.5" strokeWidth={2} aria-hidden="true" />
                </button>
              </div>
            );
          })}
        </div>,
        document.body,
      )}
    </ToastContext.Provider>
  );
}

export function useToast(): ToastContextValue {
  const context = useContext(ToastContext);
  if (!context) {
    throw new Error("useToast должен использоваться внутри ToastProvider");
  }
  return context;
}
