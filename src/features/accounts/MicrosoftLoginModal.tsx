import { useEffect, useRef, useState } from "react";
import { Check, Copy, ExternalLink, Loader2, ShieldCheck, Timer } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Modal } from "../../components/ui/Modal";
import { useToast } from "../../components/ui/Toast";
import { useShellActions } from "../../hooks/useShellActions";
import { api, toAppError } from "../../lib/ipc";
import type { AccountsView, MicrosoftFlow } from "../../lib/types";

function formatSeconds(total: number): string {
  const safe = Math.max(0, Math.floor(total));
  const minutes = Math.floor(safe / 60);
  const seconds = safe % 60;
  return `${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

export interface MicrosoftLoginModalProps {
  flow: MicrosoftFlow | null;
  onClose: () => void;
  onComplete: (view: AccountsView) => void;
}

export function MicrosoftLoginModal({ flow, onClose, onComplete }: MicrosoftLoginModalProps) {
  const { push } = useToast();
  const { openLinkSafe } = useShellActions();
  const [remaining, setRemaining] = useState(0);
  const [status, setStatus] = useState<"polling" | "error">("polling");
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const completedRef = useRef(false);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  const flowId = flow?.flowId ?? null;

  useEffect(() => {
    if (!flow || !flowId) return;
    let active = true;
    let timer: number | undefined;
    completedRef.current = false;
    setStatus("polling");
    setError(null);
    setCopied(false);
    setRemaining(flow.expiresIn);

    const countdown = window.setInterval(() => {
      if (!active) return;
      setRemaining((value) => (value > 0 ? value - 1 : 0));
    }, 1000);

    const poll = async (waitSeconds: number) => {
      try {
        const result = await api.pollMicrosoftLogin(flowId);
        if (!active) return;
        if (result.status === "complete" && result.accounts) {
          if (completedRef.current) return;
          completedRef.current = true;
          onCompleteRef.current(result.accounts);
          return;
        }
        const nextWait = result.interval ?? waitSeconds;
        timer = window.setTimeout(() => void poll(nextWait), Math.max(1, nextWait) * 1000);
      } catch (reason) {
        if (!active) return;
        const appError = toAppError(reason);
        if (appError.code === "AUTH_CANCELLED") return;
        setStatus("error");
        setError(appError.details ? `${appError.message} (${appError.details})` : appError.message);
      }
    };

    // Первый опрос выполняем после короткой паузы, чтобы пользователь успел увидеть код.
    timer = window.setTimeout(() => void poll(flow.interval), Math.max(1, Math.min(flow.interval, 5)) * 1000);

    return () => {
      active = false;
      window.clearInterval(countdown);
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [flow, flowId]);

  if (!flow) return null;

  const handleCancel = async () => {
    try {
      await api.cancelMicrosoftLogin(flow.flowId);
    } catch {
      // Поток мог уже завершиться — закрытие модалки безопасно.
    }
    onClose();
  };

  const copyCode = async () => {
    try {
      await navigator.clipboard.writeText(flow.userCode);
      setCopied(true);
      push({ tone: "success", title: "Код скопирован", description: flow.userCode });
    } catch {
      push({
        tone: "error",
        title: "Не удалось скопировать код",
        description: "Выделите код вручную и скопируйте его.",
      });
    }
  };

  return (
    <Modal
      open={Boolean(flow)}
      onClose={() => void handleCancel()}
      title="Вход через Microsoft"
      description="Откройте страницу Microsoft, введите код и подтвердите вход. Пароль вводится только на сайте Microsoft."
      size="md"
      footer={
        <Button variant="secondary" onClick={() => void handleCancel()}>
          Отменить вход
        </Button>
      }
    >
      <div className="space-y-4">
        <div className="rounded-2xl border border-sky-400/25 bg-sky-400/[0.06] px-4 py-4 text-center">
          <div className="text-[11px] font-medium uppercase tracking-[0.16em] text-frost-muted">
            Код для входа
          </div>
          <div className="mt-2 flex items-center justify-center gap-3">
            <span
              className="select-all font-mono text-3xl font-semibold tracking-[0.18em] text-frost-text"
              aria-label={`Код для входа: ${flow.userCode}`}
            >
              {flow.userCode}
            </span>
            <Button
              variant="secondary"
              size="iconSm"
              icon={copied ? Check : Copy}
              aria-label="Копировать код"
              title="Копировать код"
              onClick={() => void copyCode()}
            />
          </div>
        </div>

        <ol className="space-y-2 text-[13px] leading-relaxed text-slate-200">
          <li className="flex gap-2.5">
            <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-slate-800/80 bg-frost-bg/50 text-[11px] font-medium text-sky-300">
              1
            </span>
            <span>
              Откройте{" "}
              <button
                type="button"
                onClick={() => openLinkSafe(flow.verificationUri)}
                className="inline-flex items-center gap-1 rounded-md font-medium text-sky-300 underline-offset-2 transition-colors hover:text-sky-200 hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
              >
                {flow.verificationUri.replace(/^https?:\/\//, "")}
                <ExternalLink className="h-3 w-3" strokeWidth={2} aria-hidden="true" />
              </button>
            </span>
          </li>
          <li className="flex gap-2.5">
            <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-slate-800/80 bg-frost-bg/50 text-[11px] font-medium text-sky-300">
              2
            </span>
            <span>
              Введите код <span className="font-mono font-medium text-frost-text">{flow.userCode}</span> и
              войдите в аккаунт Microsoft с Minecraft Java Edition.
            </span>
          </li>
          <li className="flex gap-2.5">
            <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-full border border-slate-800/80 bg-frost-bg/50 text-[11px] font-medium text-sky-300">
              3
            </span>
            <span>Вернитесь в Frostborn — вход завершится автоматически.</span>
          </li>
        </ol>

        <div className="flex flex-wrap items-center gap-2">
          <Button
            variant="secondary"
            size="sm"
            icon={ExternalLink}
            onClick={() => openLinkSafe(flow.verificationUri)}
          >
            Открыть страницу Microsoft
          </Button>
        </div>

        {status === "polling" ? (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/40 px-3.5 py-3 text-xs text-frost-muted">
            <span className="inline-flex items-center gap-2">
              <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
              Ожидание подтверждения входа…
            </span>
            <span className="inline-flex items-center gap-1.5 font-mono text-slate-300">
              <Timer className="h-3.5 w-3.5" strokeWidth={1.9} aria-hidden="true" />
              {formatSeconds(remaining)}
            </span>
          </div>
        ) : null}

        {status === "error" && error ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-3.5 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {error}
          </div>
        ) : null}

        {flow.message ? (
          <p className="flex items-start gap-2 text-xs leading-relaxed text-frost-muted/80">
            <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0" strokeWidth={1.9} aria-hidden="true" />
            <span>{flow.message}</span>
          </p>
        ) : null}
      </div>
    </Modal>
  );
}
