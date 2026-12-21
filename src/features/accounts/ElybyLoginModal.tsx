import { useEffect, useRef, useState } from "react";
import { ExternalLink, Globe2, Loader2 } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Modal } from "../../components/ui/Modal";
import { useShellActions } from "../../hooks/useShellActions";
import { api, toAppError } from "../../lib/ipc";
import type { AccountsView, ElybyFlow } from "../../lib/types";

export interface ElybyLoginModalProps {
  flow: ElybyFlow | null;
  onClose: () => void;
  onComplete: (view: AccountsView) => void;
  onRetry?: () => void;
}

export function ElybyLoginModal({ flow, onClose, onComplete, onRetry }: ElybyLoginModalProps) {
  const { openLinkSafe } = useShellActions();
  const [status, setStatus] = useState<"waiting" | "error">("waiting");
  const [error, setError] = useState<string | null>(null);
  const onCompleteRef = useRef(onComplete);
  onCompleteRef.current = onComplete;

  const flowId = flow?.flowId ?? null;

  useEffect(() => {
    if (!flow || !flowId) return;
    let active = true;
    setStatus("waiting");
    setError(null);
    api
      .completeElybyLogin(flowId)
      .then((view) => {
        if (!active) return;
        onCompleteRef.current(view);
      })
      .catch((reason: unknown) => {
        if (!active) return;
        const appError = toAppError(reason);
        if (appError.code === "AUTH_CANCELLED") return;
        setStatus("error");
        setError(appError.details ? `${appError.message} (${appError.details})` : appError.message);
      });
    return () => {
      active = false;
    };
  }, [flow, flowId]);

  if (!flow) return null;

  const handleCancel = async () => {
    try {
      await api.cancelElybyLogin(flow.flowId);
    } catch {
      // Поток уже завершён — закрываем модалку.
    }
    onClose();
  };

  return (
    <Modal
      open={Boolean(flow)}
      onClose={() => void handleCancel()}
      title="Вход через Ely.by"
      description="Вход проходит на официальном сайте Ely.by в браузере. Пароль вводится только там."
      size="md"
      footer={
        <>
          <Button
            variant="secondary"
            icon={ExternalLink}
            onClick={() => openLinkSafe(flow.authUrl)}
          >
            Открыть страницу ещё раз
          </Button>
          <Button variant="secondary" onClick={() => void handleCancel()}>
            Отменить вход
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex items-start gap-3 rounded-2xl border border-sky-400/25 bg-sky-400/[0.06] px-4 py-4">
          <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border border-sky-400/20 bg-frost-bg/50 text-sky-300">
            <Globe2 className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
          </span>
          <div className="min-w-0 text-sm leading-relaxed text-frost-text">
            <div className="font-medium text-frost-text">Браузер открыт для входа</div>
            <p className="mt-1 text-xs leading-relaxed text-frost-muted">
              Войдите в аккаунт Ely.by и разрешите доступ. После подтверждения окно закроется
              автоматически.
            </p>
          </div>
        </div>

        {status === "waiting" ? (
          <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-xs text-frost-muted">
            <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
            Ожидание завершения авторизации в браузере…
          </div>
        ) : null}

        {status === "error" && error ? (
          <div className="space-y-3">
            <div
              role="alert"
              className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
            >
              {error}
            </div>
            {onRetry ? (
              <Button variant="primary" size="sm" icon={ExternalLink} onClick={onRetry}>
                Повторить вход
              </Button>
            ) : null}
          </div>
        ) : null}

      </div>
    </Modal>
  );
}
