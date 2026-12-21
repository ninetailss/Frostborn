import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  Copy,
  Download,
  Info,
  Link2,
  Loader2,
  Play,
  RadioTower,
  RefreshCw,
  Square,
  type LucideIcon,
} from "lucide-react";

import { PageHeader } from "../../components/layout/PageHeader";
import { Button } from "../../components/ui/Button";
import { Card, CardHeader } from "../../components/ui/Card";
import { Badge } from "../../components/ui/Feedback";
import { Field, Input, Select } from "../../components/ui/Form";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import { cn, formatBytes, loaderLabel } from "../../lib/format";
import { onP2pStatus } from "../../lib/events";
import { api, toAppError } from "../../lib/ipc";
import type {
  AppError,
  P2pClientStatus,
  P2pHostStatus,
  P2pJoinResult,
  P2pPreview,
  P2pStatusEvent,
} from "../../lib/types";

const IDLE_HOST: P2pHostStatus = {
  active: false,
  state: "idle",
  instanceId: null,
  instanceName: null,
  channel: null,
  localPort: null,
  url: null,
  code: null,
  warning: null,
  error: null,
  message: null,
  filesCount: 0,
  filesBytes: 0,
};

const IDLE_CLIENT: P2pClientStatus = { state: "idle", message: null, error: null };

const HOST_STEPS = [
  "Подготовка",
  "Сервер",
  "Доступ",
  "Соединение",
  "Онлайн",
] as const;

const CLIENT_STEPS: Array<{ title: string; description: string; icon: LucideIcon }> = [
  {
    title: "Проверка сборки",
    description: "Проверим код и сравним файлы с вашей сборкой.",
    icon: Link2,
  },
  {
    title: "Скачивание и очистка",
    description: "Загрузим нужные файлы, удалим лишние моды и сделаем бэкап миров.",
    icon: Download,
  },
  {
    title: "Запуск сборки",
    description: "Подготовим Java и файлы игры, перенесём ваши настройки и запустим игру.",
    icon: Play,
  },
];

function hostStepIndex(status: P2pHostStatus): number {
  if (status.state === "online") return HOST_STEPS.length - 1;
  if (status.state !== "starting") return -1;
  const message = (status.message ?? "").toLowerCase();
  if (status.channel === "cloudflared" || message.includes("cloudflare")) return 3;
  if (message.includes("upnp")) return 2;
  if (status.localPort) return 1;
  return 0;
}

function channelLabel(channel: string | null): string {
  if (channel === "upnp") return "Прямое подключение";
  if (channel === "cloudflared") return "Через интернет";
  return "—";
}

/** Понятный текст ошибки P2P без технических подробностей (URL, manifest.json, стеков). */
function friendlyP2pMessage(code: string, message: string): string {
  switch (code) {
    case "P2P_INVALID_CODE":
      return "Похоже, ссылка или код скопированы не полностью. Скопируйте приглашение целиком или попросите другое.";
    case "P2P_UNREACHABLE":
      return "Не удалось подключиться. Проверьте, что друг ещё раздаёт сборку, и доступность интернета.";
    case "P2P_INVALID_MANIFEST":
      return "Приглашение повреждено. Попросите друга нажать «Скопировать приглашение» ещё раз.";
    case "NETWORK_ERROR":
      return "Нет подключения к интернету. Проверьте сеть и попробуйте снова.";
    default:
      return message;
  }
}

function friendlyP2pError(error: AppError): string {
  return friendlyP2pMessage(error.code, error.message);
}

/** Достаёт ссылку или код из вставленного текста приглашения. */
function extractShareCode(raw: string): string {
  const text = raw.trim();
  const code = text.match(/fb1_[A-Za-z0-9_-]+/);
  if (code) return code[0];
  const url = text.match(/https?:\/\/[^\s]+/);
  if (url) return url[0];
  return text;
}

/** Готовый текст приглашения для друга: одна ссылка (или код) и куда её вставить. */
function buildInvitation(status: P2pHostStatus): string {
  const target = status.url || status.code || "";
  const name = status.instanceName ? ` «${status.instanceName}»` : "";
  return `Приглашаю в сборку${name} в Frostborn. Открой Frostborn → «Раздача сборки» → «Подключиться по коду» и вставь: ${target}`;
}

function needsAccountError(code: string): boolean {
  return ["ACCOUNT_NOT_FOUND", "AUTH_REQUIRED", "AUTH_REAUTH_REQUIRED"].includes(code);
}

interface LaunchNotice {
  tone: "warning" | "error";
  message: string;
  needsAccount: boolean;
  instanceId: string;
}

export function P2pPage() {
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const navigate = useNavigate();

  const instancesResource = useResource(() => api.listInstances(), []);
  useDataChanged(["instances"], instancesResource.reload);
  const instances = instancesResource.data?.instances ?? [];

  const [hostStatus, setHostStatus] = useState<P2pHostStatus>(IDLE_HOST);
  const [clientStatus, setClientStatus] = useState<P2pClientStatus>(IDLE_CLIENT);
  const [hostInstanceId, setHostInstanceId] = useState("");
  const [hostTouched, setHostTouched] = useState(false);
  const [hostBusy, setHostBusy] = useState(false);
  const [hostStopping, setHostStopping] = useState(false);
  const [hostError, setHostError] = useState<string | null>(null);

  const [joinCode, setJoinCode] = useState("");
  const [joinTargetId, setJoinTargetId] = useState("");
  const [preview, setPreview] = useState<P2pPreview | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [joining, setJoining] = useState(false);
  const [joinTaskId, setJoinTaskId] = useState<string | null>(null);
  const [joinCancelling, setJoinCancelling] = useState(false);
  const [joinError, setJoinError] = useState<string | null>(null);
  const [joinResult, setJoinResult] = useState<P2pJoinResult | null>(null);
  const [launchingGame, setLaunchingGame] = useState(false);
  const [launchNotice, setLaunchNotice] = useState<LaunchNotice | null>(null);
  const [statusError, setStatusError] = useState<string | null>(null);
  const statusEventSeenRef = useRef(false);
  const statusRequestRef = useRef(0);

  const loadStatus = useCallback(async () => {
    const requestId = ++statusRequestRef.current;
    setStatusError(null);
    try {
      const response = await api.p2pGetStatus();
      if (requestId !== statusRequestRef.current) return;
      // Если событие p2p-status уже пришло, ответ get_status может быть старше — не перезаписываем.
      if (!statusEventSeenRef.current) {
        setHostStatus(response.host);
        setClientStatus(response.client);
      }
      if (response.host.instanceId) {
        setHostInstanceId(response.host.instanceId);
        setHostTouched(true);
      }
    } catch (reason) {
      if (requestId !== statusRequestRef.current) return;
      setStatusError(friendlyP2pError(toAppError(reason)));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    void loadStatus();

    onP2pStatus((event: P2pStatusEvent) => {
      if (disposed) return;
      statusEventSeenRef.current = true;
      if (event.role === "host") {
        setHostStatus((previous) => {
          if (event.state === "idle") {
            return IDLE_HOST;
          }
          const next: P2pHostStatus = {
            ...previous,
            state: event.state,
            active: event.state === "online" ? true : event.state === "error" ? false : previous.active,
            channel: event.channel ?? previous.channel,
            url: event.url ?? previous.url,
            code: event.code ?? previous.code,
            localPort: event.localPort ?? previous.localPort,
            error: event.state === "error" ? event.error ?? previous.error ?? "Ошибка раздачи" : null,
            message: event.message ?? previous.message,
          };
          if (event.state === "starting" && event.message) {
            next.error = null;
          }
          return next;
        });
      } else {
        setClientStatus({
          state: event.state,
          message: event.message ?? null,
          error: event.error ?? null,
        });
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      statusRequestRef.current += 1;
      unlisten?.();
    };
  }, [loadStatus]);

  useEffect(() => {
    if (hostStatus.active && hostStatus.instanceId) return;
    if (hostInstanceId && !instances.some((instance) => instance.id === hostInstanceId)) {
      setHostInstanceId("");
      setHostTouched(false);
      return;
    }
    if (!hostTouched && !hostInstanceId && instances.length > 0) {
      const candidate = instances.find((instance) => !instance.running) ?? instances[0];
      setHostInstanceId(candidate.id);
    }
  }, [instances, hostInstanceId, hostTouched, hostStatus.active, hostStatus.instanceId]);

  const selectedHostInstance = useMemo(
    () => instances.find((instance) => instance.id === hostInstanceId) ?? null,
    [instances, hostInstanceId],
  );
  const selectedJoinTarget = useMemo(
    () => instances.find((instance) => instance.id === joinTargetId) ?? null,
    [instances, joinTargetId],
  );
  const joinProgress = joinTaskId ? tasks[joinTaskId] : undefined;

  const copyText = async (text: string, label: string) => {
    try {
      await navigator.clipboard.writeText(text);
      push({
        tone: "success",
        title: `${label} скопирован`,
        description: text.length > 64 ? `${text.slice(0, 64)}…` : text,
      });
    } catch {
      push({
        tone: "error",
        title: `Не удалось скопировать ${label.toLowerCase()}`,
        description: "Буфер обмена недоступен в этой среде.",
      });
    }
  };

  const handleStartHost = async () => {
    if (hostBusy || hostStatus.state === "starting" || hostStatus.state === "stopping") return;
    if (!hostInstanceId) {
      push({ tone: "error", title: "Выберите сборку", description: "Укажите сборку для раздачи." });
      return;
    }
    setHostBusy(true);
    setHostError(null);
    try {
      const status = await api.p2pStartHost(hostInstanceId);
      setHostStatus(status);
      push({
        tone: "success",
        title: "Раздача запущена",
        description: `Подключение: ${channelLabel(status.channel)} · файлов: ${status.filesCount} (${formatBytes(status.filesBytes)}).`,
      });
      if (status.instanceId) {
        setHostInstanceId(status.instanceId);
        setHostTouched(true);
      }
    } catch (reason) {
      const error = toAppError(reason);
      const message = friendlyP2pError(error);
      setHostError(message);
      try {
        const current = await api.p2pGetStatus();
        setHostStatus(current.host);
      } catch {
        setHostStatus({ ...IDLE_HOST, state: "error", error: message });
      }
    } finally {
      setHostBusy(false);
    }
  };

  const handleStopHost = async () => {
    if (hostStopping) return;
    setHostStopping(true);
    setHostError(null);
    try {
      const status = await api.p2pStopHost();
      setHostStatus(status);
      push({
        tone: "info",
        title: "Раздача остановлена",
        description: "Сервер и подключение закрыты.",
      });
    } catch (reason) {
      const error = toAppError(reason);
      push({ tone: "error", title: "Не удалось остановить раздачу", description: friendlyP2pError(error) });
    } finally {
      setHostStopping(false);
    }
  };

  const resetClientOutput = () => {
    setPreview(null);
    setPreviewError(null);
    setJoinError(null);
    setJoinResult(null);
    setLaunchNotice(null);
  };

  const handlePreview = async () => {
    if (previewing || joining || launchingGame) return;
    const trimmed = extractShareCode(joinCode);
    if (!trimmed) return;
    setPreviewing(true);
    setPreview(null);
    setPreviewError(null);
    setJoinError(null);
    setJoinResult(null);
    setLaunchNotice(null);
    try {
      const result = await api.p2pPreviewJoin(trimmed, joinTargetId || null);
      setPreview(result);
      push({
        tone: "info",
        title: "Подключение проверено",
        description: `К загрузке: ${result.downloadFiles} (${formatBytes(result.downloadBytes)}).`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      setPreviewError(friendlyP2pError(error));
    } finally {
      setPreviewing(false);
    }
  };

  const cancelJoin = async () => {
    if (!joinTaskId || joinCancelling) return;
    setJoinCancelling(true);
    try {
      await api.cancelTask(joinTaskId);
    } catch {
      setJoinCancelling(false);
    }
  };

  const launchSyncedInstance = async (instanceId: string) => {
    setLaunchingGame(true);
    setLaunchNotice(null);
    try {
      await api.launchInstance(instanceId);
      push({
        tone: "success",
        title: "Игра запускается",
        description: "Сборка синхронизирована — открываем консоль игры.",
      });
      navigate(`/instances/${instanceId}?tab=console`);
    } catch (reason) {
      const error = toAppError(reason);
      const accountIssue = needsAccountError(error.code);
      setLaunchNotice({
        tone: accountIssue ? "warning" : "error",
        message: accountIssue ? error.message : friendlyP2pError(error),
        needsAccount: accountIssue,
        instanceId,
      });
    } finally {
      setLaunchingGame(false);
    }
  };

  const handleJoin = async () => {
    if (!preview || joining || launchingGame) return;
    const trimmed = extractShareCode(joinCode);
    if (!trimmed) return;
    const taskId = crypto.randomUUID();
    setJoining(true);
    setJoinTaskId(taskId);
    setJoinCancelling(false);
    setJoinError(null);
    setJoinResult(null);
    setLaunchNotice(null);
    let result: P2pJoinResult | null = null;
    try {
      result = await api.p2pJoin(trimmed, joinTargetId || null, taskId);
      setJoinResult(result);
      setPreview(null);
      instancesResource.reload();
      push({
        tone: "success",
        title: "Синхронизация завершена",
        description: `Скачано файлов: ${result.downloaded} · удалено лишних: ${result.removed} · без изменений: ${result.skipped}.`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        setJoinError("Синхронизация отменена. Файлы сборки не изменены.");
        push({ tone: "info", title: "Синхронизация отменена" });
      } else {
        setJoinError(friendlyP2pError(error));
      }
    } finally {
      setJoining(false);
      setJoinTaskId(null);
      setJoinCancelling(false);
    }
    if (result) {
      await launchSyncedInstance(result.instanceId);
    }
  };

  const hostActive = hostStatus.state === "online";
  const hostStarting = hostBusy || hostStatus.state === "starting";
  const hostStoppingState = hostStopping || hostStatus.state === "stopping";
  const hostBusyOverall = hostStarting || hostStoppingState;
  const stepIndex = hostStepIndex(hostStatus);
  const channelText = hostStatus.channel ? channelLabel(hostStatus.channel) : null;
  const internetNotice =
    hostStatus.channel === "cloudflared" ||
    (hostStatus.warning ? /upnp|cloudflare|туннел|health|cgnat/i.test(hostStatus.warning) : false);
  const invitationText = hostActive ? buildInvitation(hostStatus) : "";

  const downloadList = preview ? [...preview.missing, ...preview.changed] : [];
  const extraList = preview?.extra ?? [];

  return (
    <div>
      <PageHeader
        title="Раздача сборки"
        description="Передайте сборку другу напрямую: он получит копию модов, настроек и ресурспаков по коду или ссылке."
      />

      {statusError ? (
        <div
          role="alert"
          className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-frost-danger/25 bg-frost-danger/[0.05] px-4 py-3 text-sm text-frost-danger"
        >
          <span>Не удалось получить состояние раздачи: {statusError}</span>
          <Button variant="secondary" size="sm" icon={RefreshCw} onClick={() => void loadStatus()}>
            Повторить
          </Button>
        </div>
      ) : null}

      <div className="grid items-start gap-5 xl:grid-cols-2">
        <Card className="min-w-0 p-5">
          <CardHeader
            icon={RadioTower}
            title="Раздать сборку"
            description="Друг получит копию вашей сборки — доступ к остальным файлам не даётся."
            action={
              hostActive ? (
                <Badge tone="success" icon={Check}>
                  Онлайн
                </Badge>
              ) : hostStatus.state === "starting" ? (
                <Badge tone="accent">Запуск…</Badge>
              ) : hostStatus.state === "stopping" ? (
                <Badge tone="warning">Остановка…</Badge>
              ) : hostStatus.state === "error" ? (
                <Badge tone="danger">Ошибка</Badge>
              ) : (
                <Badge tone="neutral">Не активна</Badge>
              )
            }
          />

          <div className="mt-5 space-y-4">
            <Field label="Сборка для раздачи" htmlFor="p2p-host-instance">
              <Select
                id="p2p-host-instance"
                value={hostStatus.active && hostStatus.instanceId ? hostStatus.instanceId : hostInstanceId}
                onChange={(event) => {
                  setHostInstanceId(event.target.value);
                  setHostTouched(true);
                  setHostError(null);
                }}
                disabled={hostBusyOverall || hostActive}
                aria-label="Сборка для раздачи"
              >
                {instances.length === 0 ? (
                  <option value="">Сборки ещё не созданы</option>
                ) : null}
                {hostStatus.instanceId &&
                !instances.some((instance) => instance.id === hostStatus.instanceId) ? (
                  <option value={hostStatus.instanceId}>
                    {hostStatus.instanceName ?? "Текущая сборка"}
                  </option>
                ) : null}
                {instances.map((instance) => (
                  <option key={instance.id} value={instance.id} disabled={instance.running}>
                    {instance.name} · Minecraft {instance.minecraftVersion} ·{" "}
                    {loaderLabel(instance.loader.kind)}
                    {instance.running ? " (запущена)" : ""}
                  </option>
                ))}
              </Select>
            </Field>

            <div className="space-y-2">
              <div className="text-sm font-medium leading-5 text-frost-muted">
                Запуск раздачи
              </div>
              <div
                role="status"
                className={cn(
                  "flex items-start gap-2 rounded-xl border px-4 py-3 text-xs leading-relaxed",
                  hostActive
                    ? "border-frost-success/25 bg-frost-success/[0.06] text-frost-muted"
                    : hostStarting || hostStoppingState
                      ? "border-sky-400/25 bg-sky-400/[0.06] text-frost-muted"
                      : "border-slate-800/80 bg-frost-bg/35 text-frost-muted",
                )}
              >
                {hostStarting || hostStoppingState ? (
                  <Loader2 className="mt-0.5 h-4 w-4 shrink-0 animate-spin text-sky-300" aria-hidden="true" />
                ) : hostActive ? (
                  <Check className="mt-0.5 h-4 w-4 shrink-0 text-frost-success" strokeWidth={2} aria-hidden="true" />
                ) : (
                  <RadioTower className="mt-0.5 h-4 w-4 shrink-0 text-frost-muted" strokeWidth={1.9} aria-hidden="true" />
                )}
                <span>
                  {hostStoppingState
                    ? "Останавливаем раздачу…"
                    : hostStatus.state === "starting"
                      ? `Запускаем раздачу: ${HOST_STEPS[Math.max(0, stepIndex)].toLowerCase()}… Обычно это занимает около минуты.`
                      : hostActive
                        ? `Раздача активна${channelText ? ` · ${channelText.toLowerCase()}` : ""}. Друг может подключиться по приглашению.`
                        : "Нажмите «Начать раздачу» — обычно запуск занимает около минуты."}
                </span>
              </div>
            </div>

            {hostError ? (
              <div
                role="alert"
                className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
              >
                {hostError}
              </div>
            ) : null}

            {hostStatus.error && hostStatus.state === "error" && hostStatus.error !== hostError ? (
              <div
                role="alert"
                className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
              >
                {friendlyP2pMessage("P2P_UNREACHABLE", hostStatus.error)}
              </div>
            ) : null}

            {internetNotice ? (
              <div className="flex items-start gap-2 rounded-xl border border-sky-400/20 bg-sky-400/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-muted">
                <Info className="mt-0.5 h-4 w-4 shrink-0 text-sky-300" strokeWidth={1.9} aria-hidden="true" />
                <span>Раздача идёт через интернет — настраивать роутер не нужно.</span>
              </div>
            ) : null}

            {hostActive ? (
              <div className="space-y-3 rounded-xl border border-sky-400/25 bg-sky-400/[0.05] p-4">
                <div className="text-sm leading-relaxed text-frost-text">
                  Друг получит копию сборки — доступ к остальным файлам не даётся.
                </div>
                <Button
                  variant="primary"
                  icon={Copy}
                  className="w-full"
                  disabled={!hostStatus.url && !hostStatus.code}
                  onClick={() => void copyText(invitationText, "Текст приглашения")}
                >
                  Скопировать приглашение
                </Button>
                <p className="text-xs leading-relaxed text-frost-muted">
                  В приглашении уже есть готовая ссылка и подсказка, куда её вставить.
                </p>
                <div className="flex flex-wrap gap-1.5">
                  {channelText ? <Badge tone="accent">{channelText}</Badge> : null}
                  <Badge tone="neutral">
                    Файлов: {hostStatus.filesCount} · {formatBytes(hostStatus.filesBytes)}
                  </Badge>
                </div>
                <details className="group rounded-lg border border-slate-800/80 bg-frost-bg/35">
                  <summary className="flex cursor-pointer list-none items-center justify-between gap-2 rounded-lg px-3 py-2.5 text-xs font-medium text-frost-muted transition-colors hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 [&::-webkit-details-marker]:hidden">
                    <span>Подробнее: код и ссылка</span>
                    <ChevronDown
                      className="h-4 w-4 shrink-0 transition-transform duration-150 group-open:rotate-180"
                      strokeWidth={1.9}
                      aria-hidden="true"
                    />
                  </summary>
                  <div className="space-y-3 border-t border-slate-800/60 p-3">
                    <div>
                      <div className="text-xs font-medium text-frost-muted">Код подключения</div>
                      <div className="mt-2 flex items-start justify-between gap-3">
                        <span className="min-w-0 select-all break-all font-mono text-xs text-frost-accent-hover">
                          {hostStatus.code}
                        </span>
                        <Button
                          variant="secondary"
                          size="iconSm"
                          aria-label="Копировать код подключения"
                          title="Копировать код подключения"
                          disabled={!hostStatus.code}
                          onClick={() => hostStatus.code && void copyText(hostStatus.code, "Код")}
                        >
                          <Copy className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                        </Button>
                      </div>
                    </div>
                    <div className="border-t border-slate-800/60 pt-3">
                      <div className="text-xs font-medium text-frost-muted">Прямая ссылка</div>
                      <div className="mt-2 flex items-start justify-between gap-3">
                        <span className="min-w-0 select-all break-all font-mono text-xs leading-relaxed text-frost-muted">
                          {hostStatus.url}
                        </span>
                        <Button
                          variant="secondary"
                          size="sm"
                          icon={Link2}
                          disabled={!hostStatus.url}
                          onClick={() => hostStatus.url && void copyText(hostStatus.url, "Ссылка")}
                        >
                          Копировать
                        </Button>
                      </div>
                    </div>
                  </div>
                </details>
              </div>
            ) : (
              <div className="rounded-xl border border-dashed border-slate-800/80 bg-frost-bg/25 px-4 py-4 text-xs leading-relaxed text-frost-muted">
                После запуска здесь появится кнопка «Скопировать приглашение» — одна ссылка для друга.
              </div>
            )}

            {hostActive ? (
              <Button
                variant="danger"
                icon={Square}
                loading={hostStoppingState}
                disabled={hostStarting}
                className="w-full"
                onClick={() => void handleStopHost()}
              >
                {hostStoppingState ? "Остановка раздачи…" : "Остановить раздачу"}
              </Button>
            ) : (
              <Button
                variant="primary"
                icon={RadioTower}
                loading={hostStarting}
                disabled={
                  hostBusyOverall ||
                  instances.length === 0 ||
                  !hostInstanceId ||
                  Boolean(selectedHostInstance?.running)
                }
                className="w-full"
                onClick={() => void handleStartHost()}
              >
                {hostStarting
                  ? "Запуск раздачи…"
                  : hostStatus.state === "error"
                    ? "Повторить раздачу"
                    : "Начать раздачу"}
              </Button>
            )}

            {instances.length === 0 ? (
              <p className="text-xs leading-relaxed text-frost-muted">
                Нет доступных сборок.{" "}
                <Link
                  to="/instances"
                  className="font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                >
                  Создайте сборку
                </Link>{" "}
                или импортируйте готовую, чтобы начать раздачу.
              </p>
            ) : selectedHostInstance?.running && !hostActive ? (
              <p className="text-xs leading-relaxed text-frost-warning">
                Сборка «{selectedHostInstance.name}» запущена — остановите игру или выберите другую сборку
                для раздачи.
              </p>
            ) : (
              <p className="text-xs leading-relaxed text-frost-muted">
                Способ подключения выбирается автоматически. Если прямой доступ недоступен, раздача
                пойдёт через интернет.
              </p>
            )}
          </div>
        </Card>

        <Card className="min-w-0 p-5">
          <CardHeader
            icon={Download}
            title="Подключиться по коду"
            description="Вставьте приглашение от друга, чтобы получить сборку и запустить её."
            action={
              clientStatus.state !== "idle" && clientStatus.state !== "error" ? (
                <Badge tone={clientStatus.state === "done" ? "success" : "accent"}>
                  {clientStatus.state === "preview"
                    ? "Превью"
                    : clientStatus.state === "done"
                      ? "Готово"
                      : clientStatus.state === "syncing"
                        ? "Синхронизация"
                        : "В процессе"}
                </Badge>
              ) : clientStatus.state === "error" ? (
                <Badge tone="danger">Ошибка</Badge>
              ) : (
                <Badge tone="neutral">Ожидание</Badge>
              )
            }
          />

          <div className="mt-5 space-y-4">
            <Field
              label="Приглашение, код или ссылка"
              htmlFor="p2p-join-code"
              hint="Попросите друга нажать «Скопировать приглашение» и вставьте сюда всё сообщение."
            >
              <Input
                id="p2p-join-code"
                value={joinCode}
                onChange={(event) => {
                  setJoinCode(event.target.value);
                  resetClientOutput();
                }}
                disabled={joining || launchingGame}
                placeholder="Вставьте приглашение, код или ссылку…"
                className="font-mono text-xs"
                autoComplete="off"
                spellCheck={false}
              />
            </Field>

            <Field
              label="Целевая сборка"
              htmlFor="p2p-join-target"
              hint="Можно создать новую сборку или обновить существующую с той же версией Minecraft и загрузчиком."
            >
              <Select
                id="p2p-join-target"
                value={joinTargetId}
                onChange={(event) => {
                  setJoinTargetId(event.target.value);
                  resetClientOutput();
                }}
                disabled={joining || launchingGame || previewing}
              >
                <option value="">Создать новую сборку из раздачи</option>
                {instances.map((instance) => (
                  <option key={instance.id} value={instance.id} disabled={instance.running}>
                    {instance.name} · Minecraft {instance.minecraftVersion} ·{" "}
                    {loaderLabel(instance.loader.kind)}
                    {instance.running ? " (запущена)" : ""}
                  </option>
                ))}
              </Select>
            </Field>

            {previewing ? (
              <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-5 text-sm text-frost-muted">
                <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
                Подключение к другу и проверка сборки…
              </div>
            ) : joinResult ? (
              <div className="space-y-3 rounded-xl border border-frost-success/25 bg-frost-success/[0.05] p-4">
                <div className="flex items-start gap-2">
                  <CheckCircle2
                    className="mt-0.5 h-4 w-4 shrink-0 text-frost-success"
                    strokeWidth={1.9}
                    aria-hidden="true"
                  />
                  <div className="min-w-0">
                    <div className="text-sm font-medium text-frost-text">
                      Синхронизация завершена
                    </div>
                    <p className="mt-1 text-xs leading-relaxed text-frost-muted">
                      {joinResult.createdNew
                        ? "Создана новая сборка"
                        : "Сборка обновлена"}
                      : «<span className="text-frost-text">{joinResult.instanceName}</span>». Скачано
                      файлов: {joinResult.downloaded} ({formatBytes(joinResult.bytesDownloaded)}), удалено
                      лишних: {joinResult.removed}, без изменений: {joinResult.skipped}.
                    </p>
                  </div>
                </div>

                {launchingGame ? (
                  <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3 text-xs text-frost-muted">
                    <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
                    Подготовка файлов и запуск игры…
                  </div>
                ) : null}

                {launchNotice ? (
                  <div
                    role={launchNotice.tone === "error" ? "alert" : "status"}
                    className={cn(
                      "space-y-3 rounded-xl border px-4 py-3 text-xs leading-relaxed",
                      launchNotice.tone === "warning"
                        ? "border-frost-warning/25 bg-frost-warning/[0.06] text-frost-warning"
                        : "border-frost-danger/25 bg-frost-danger/[0.06] text-frost-danger",
                    )}
                  >
                    <div>
                      {launchNotice.needsAccount
                        ? `Для запуска сборки нужен активный аккаунт. ${launchNotice.message}`
                        : `Сборка синхронизирована, но автоматический запуск не удался: ${launchNotice.message}`}
                    </div>
                    <div className="flex flex-wrap items-center gap-2">
                      {launchNotice.needsAccount ? (
                        <Link
                          to="/accounts"
                          className="rounded-md font-medium text-sky-300 underline-offset-2 transition-colors hover:text-frost-accent-hover hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                        >
                          Перейти к аккаунтам
                        </Link>
                      ) : null}
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={RefreshCw}
                        loading={launchingGame}
                        onClick={() => void launchSyncedInstance(joinResult.instanceId)}
                      >
                        Повторить запуск
                      </Button>
                      <Link
                        to={`/instances/${joinResult.instanceId}?tab=console`}
                        className="rounded-md font-medium text-sky-300 underline-offset-2 transition-colors hover:text-frost-accent-hover hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                      >
                        Открыть сборку
                      </Link>
                    </div>
                  </div>
                ) : null}

                <div className="flex flex-wrap gap-2">
                  <Link
                    to={`/instances/${joinResult.instanceId}`}
                    className="inline-flex h-8 items-center rounded-lg border border-slate-800/80 bg-frost-card/80 px-3 text-xs font-medium text-frost-text transition-colors hover:border-sky-400/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  >
                    Открыть сборку «{joinResult.instanceName}»
                  </Link>
                </div>
              </div>
            ) : preview ? (
              <div className="space-y-3 rounded-xl border border-slate-800/80 bg-frost-bg/30 p-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <Badge tone="accent">Minecraft {preview.profile.minecraftVersion}</Badge>
                    <Badge tone={preview.profile.loaderKind === "vanilla" ? "neutral" : "success"}>
                      {loaderLabel(preview.profile.loaderKind)}
                      {preview.profile.loaderVersion ? ` ${preview.profile.loaderVersion}` : ""}
                    </Badge>
                  </div>
                  <Badge tone={preview.willCreateNew ? "success" : "accent"}>
                    {preview.willCreateNew
                      ? "Будет создана новая сборка"
                      : `Цель: ${preview.targetInstanceName ?? "существующая сборка"}`}
                  </Badge>
                </div>

                <div className="text-xs leading-relaxed text-frost-muted">
                  Сборка «<span className="text-frost-text">{preview.profile.name}</span>» · файлов в
                  раздаче: {preview.filesTotal} ({formatBytes(preview.filesBytes)}).
                </div>

                {preview.emptyWarning ? (
                  <div className="flex items-start gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-3 py-3 text-xs leading-relaxed text-frost-warning">
                    <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
                    <span>В раздаче нет файлов — будет создана пустая сборка.</span>
                  </div>
                ) : null}

                <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
                  <div className="rounded-lg border border-slate-800/80 bg-frost-bg/40 px-3 py-2 text-center">
                    <div className="text-sm font-semibold text-frost-text">{preview.downloadFiles}</div>
                    <div className="text-xs text-frost-muted">к загрузке</div>
                  </div>
                  <div className="rounded-lg border border-slate-800/80 bg-frost-bg/40 px-3 py-2 text-center">
                    <div className="text-sm font-semibold text-frost-text">
                      {formatBytes(preview.downloadBytes)}
                    </div>
                    <div className="text-xs text-frost-muted">объём загрузки</div>
                  </div>
                  <div className="rounded-lg border border-slate-800/80 bg-frost-bg/40 px-3 py-2 text-center">
                    <div className="text-sm font-semibold text-frost-text">{preview.extra.length}</div>
                    <div className="text-xs text-frost-muted">лишних удалить</div>
                  </div>
                  <div className="rounded-lg border border-slate-800/80 bg-frost-bg/40 px-3 py-2 text-center">
                    <div className="text-sm font-semibold text-frost-text">{preview.skippedFiles}</div>
                    <div className="text-xs text-frost-muted">без изменений</div>
                  </div>
                </div>

                {downloadList.length > 0 ? (
                  <div>
                    <div className="text-xs font-medium text-frost-muted">
                      {preview.willCreateNew ? "Файлы к загрузке" : "Скачать / обновить"}
                    </div>
                    <ul className="mt-2 max-h-32 space-y-1 overflow-y-auto pr-1 text-xs text-frost-muted">
                      {downloadList.slice(0, 12).map((file) => (
                        <li key={file.path} className="flex items-center justify-between gap-2">
                          <span className="truncate font-mono text-frost-muted" title={file.path}>
                            {file.path}
                          </span>
                          <span className="shrink-0">{formatBytes(file.size)}</span>
                        </li>
                      ))}
                      {downloadList.length > 12 ? (
                        <li className="text-frost-muted">… и ещё {downloadList.length - 12}</li>
                      ) : null}
                    </ul>
                  </div>
                ) : null}

                {extraList.length > 0 ? (
                  <div>
                    <div className="text-xs font-medium text-frost-muted">
                      Будут удалены как лишние
                    </div>
                    <ul className="mt-2 max-h-24 space-y-1 overflow-y-auto pr-1 text-xs text-frost-muted">
                      {extraList.slice(0, 12).map((path) => (
                        <li key={path} className="truncate font-mono text-frost-muted" title={path}>
                          {path}
                        </li>
                      ))}
                      {extraList.length > 12 ? (
                        <li className="text-frost-muted">… и ещё {extraList.length - 12}</li>
                      ) : null}
                    </ul>
                  </div>
                ) : null}
              </div>
            ) : previewError ? (
              <div
                role="alert"
                className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
              >
                {previewError}
              </div>
            ) : (
              <div className="rounded-xl border border-dashed border-slate-800/80 bg-frost-bg/25 px-4 py-5 text-center">
                <span className="mx-auto flex h-10 w-10 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-card text-sky-300">
                  <Link2 className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
                </span>
                <div className="mt-2 text-sm font-medium text-frost-text">Превью сборки</div>
                <p className="mx-auto mt-1 max-w-md text-xs leading-relaxed text-frost-muted">
                  Здесь появится версия Minecraft, загрузчик, число файлов и список изменений.
                </p>
              </div>
            )}

            {joinProgress && joining ? (
              <TaskProgressView
                task={joinProgress}
                onCancel={cancelJoin}
                cancelling={joinCancelling}
              />
            ) : null}

            {joinError ? (
              <div
                role="alert"
                className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
              >
                {joinError}
              </div>
            ) : null}

            <div className="flex flex-wrap gap-2">
              <Button
                variant="secondary"
                icon={RefreshCw}
                loading={previewing}
                disabled={!extractShareCode(joinCode) || previewing || joining || launchingGame}
                onClick={() => void handlePreview()}
              >
                Проверить
              </Button>
              <Button
                variant="primary"
                icon={Play}
                loading={joining || launchingGame}
                disabled={
                  !preview ||
                  !extractShareCode(joinCode) ||
                  previewing ||
                  joining ||
                  launchingGame ||
                  Boolean(selectedJoinTarget?.running)
                }
                className="min-w-[200px] flex-1"
                onClick={() => void handleJoin()}
              >
                {launchingGame ? "Запуск игры…" : joining ? "Синхронизация…" : "Подключиться и играть"}
              </Button>
            </div>

            {selectedJoinTarget?.running ? (
              <p className="text-xs leading-relaxed text-frost-warning">
                Целевая сборка «{selectedJoinTarget.name}» запущена — остановите игру или выберите создание
                новой сборки.
              </p>
            ) : null}

            {clientStatus.message && !preview && !joinResult && !joining ? (
              <p className="text-xs leading-relaxed text-frost-muted">{clientStatus.message}</p>
            ) : null}

            <ul className="space-y-3 border-t border-slate-800/60 pt-4">
              {CLIENT_STEPS.map((step, index) => {
                const Icon = step.icon;
                return (
                  <li key={step.title} className="flex items-start gap-3">
                    <span className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-slate-800/80 bg-frost-bg/40 text-frost-muted">
                      <Icon className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                    </span>
                    <div className="min-w-0">
                      <div className="text-sm font-medium text-frost-text">
                        <span className="mr-1.5 font-mono text-xs text-frost-muted">{index + 1}.</span>
                        {step.title}
                      </div>
                      <p className="mt-0.5 text-xs leading-relaxed text-frost-muted">{step.description}</p>
                    </div>
                  </li>
                );
              })}
            </ul>
          </div>
        </Card>
      </div>
    </div>
  );
}
