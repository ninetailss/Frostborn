import {
  createContext,
  useCallback,
  useContext,
  useEffect,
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

const TOAST_DURATION_MS = 5200;
const TOAST_ERROR_DURATION_MS = 10000;

/** Карточка уведомления: таймер ставится на паузу при наведении и фокусе (WCAG 2.2.1). */
function ToastCard({ toast, onDismiss }: { toast: ToastItem; onDismiss: (id: number) => void }) {
  const [paused, setPaused] = useState(false);
  const meta = TOAST_META[toast.tone];
  const Icon = meta.icon;

  useEffect(() => {
    if (paused) return;
    const duration = toast.tone === "error" ? TOAST_ERROR_DURATION_MS : TOAST_DURATION_MS;
    const timer = window.setTimeout(() => onDismiss(toast.id), duration);
    return () => window.clearTimeout(timer);
  }, [toast.id, toast.tone, paused, onDismiss]);

  return (
    <div
      role={toast.tone === "error" ? "alert" : "status"}
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onFocusCapture={() => setPaused(true)}
      onBlurCapture={() => setPaused(false)}
      className="pointer-events-auto flex animate-toast-in items-start gap-3 rounded-xl border border-slate-800/80 bg-frost-sidebar/95 px-4 py-3 shadow-xl shadow-black/20 backdrop-blur-2xl"
    >
      <Icon
        className={cn("mt-0.5 h-[18px] w-[18px] shrink-0", meta.iconClass)}
        strokeWidth={1.9}
        aria-hidden="true"
      />
      <div className="min-w-0 flex-1">
        <p className="break-words text-sm font-medium leading-5 text-frost-text">{toast.title}</p>
        {toast.description ? (
          <p className="mt-0.5 break-words text-xs leading-relaxed text-frost-muted">
            {toast.description}
          </p>
        ) : null}
      </div>
      <button
        type="button"
        onClick={() => onDismiss(toast.id)}
        className="-mr-1 -mt-0.5 inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-frost-muted transition-colors hover:bg-white/[0.05] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
        aria-label="Закрыть уведомление"
      >
        <X className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
      </button>
    </div>
  );
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const nextId = useRef(1);

  const remove = useCallback((id: number) => {
    setToasts((previous) => previous.filter((toast) => toast.id !== id));
  }, []);

  const push = useCallback((input: ToastInput) => {
    const tone = input.tone ?? "info";
    const description = input.description?.trim() || undefined;
    setToasts((previous) => {
      // Одинаковые уведомления не дублируются: обновляем существующее, не плодя стопку.
      const duplicate = previous.find(
        (toast) =>
          toast.tone === tone &&
          toast.title === input.title &&
          toast.description === description,
      );
      if (duplicate) {
        return [...previous.filter((toast) => toast.id !== duplicate.id), duplicate];
      }
      const id = nextId.current;
      nextId.current += 1;
      const item: ToastItem = {
        id,
        tone,
        title: input.title,
        description,
      };
      return [...previous.slice(-2), item];
    });
  }, []);

  const value = useMemo(() => ({ push }), [push]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      {createPortal(
        <div
          className="pointer-events-none fixed bottom-5 right-5 z-[80] flex w-[min(380px,calc(100vw-40px))] flex-col gap-2"
          aria-live="polite"
          aria-atomic="false"
        >
          {toasts.map((toast) => (
            <ToastCard key={toast.id} toast={toast} onDismiss={remove} />
          ))}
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
