import { useEffect, useId, useRef, useState } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  ArrowLeft,
  FolderOpen,
  Globe2,
  LayoutDashboard,
  Package,
  Play,
  SlidersHorizontal,
  Square,
  Terminal,
  Trash2,
  UserRound,
} from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Card } from "../../components/ui/Card";
import { ConfirmDialog } from "../../components/ui/ConfirmDialog";
import { Badge, ErrorState, Skeleton } from "../../components/ui/Feedback";
import { Field, Input } from "../../components/ui/Form";
import { Tabs, tabPanelProps, type TabItem } from "../../components/ui/Tabs";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import { useShellActions } from "../../hooks/useShellActions";
import {
  formatDate,
  formatPlaytime,
  loaderLabel,
  monogram,
} from "../../lib/format";
import { onGameState } from "../../lib/events";
import { api, findLaunchAccount, toAppError } from "../../lib/ipc";
import type { AccountsView, InstanceDetail } from "../../lib/types";
import { ConsoleTab } from "./tabs/ConsoleTab";
import { LaunchSettingsTab } from "./tabs/LaunchSettingsTab";
import { ModsTab } from "./tabs/ModsTab";
import { OverviewTab } from "./tabs/OverviewTab";
import { WorldsBackupsTab } from "./tabs/WorldsBackupsTab";

type TabValue = "overview" | "mods" | "worlds" | "launch" | "console";
const TAB_VALUES: TabValue[] = ["overview", "mods", "worlds", "launch", "console"];

const TABS: TabItem<TabValue>[] = [
  { value: "overview", label: "Обзор", icon: LayoutDashboard },
  { value: "mods", label: "Моды", icon: Package },
  { value: "worlds", label: "Миры и бэкапы", icon: Globe2 },
  { value: "launch", label: "Настройки запуска", icon: SlidersHorizontal },
  { value: "console", label: "Консоль", icon: Terminal },
];

export function InstancePage() {
  const { instanceId = "" } = useParams<{ instanceId: string }>();
  const navigate = useNavigate();
  const { push } = useToast();
  const { latest } = useTaskProgress();
  const { openFolderSafe } = useShellActions();
  const [searchParams, setSearchParams] = useSearchParams();
  const tabsIdBase = useId();

  const resource = useResource(() => api.getInstance(instanceId), [instanceId]);
  const accountsResource = useResource<AccountsView>(() => api.listAccounts(), []);
  useDataChanged(["instances"], resource.reload);
  useDataChanged(["accounts"], accountsResource.reload);

  // Статус игры (запуск → окно готово → завершение/краш) приходит событием: обновляем шапку.
  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    onGameState((event) => {
      if (disposed || event.instanceId !== instanceId) return;
      resource.reload();
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instanceId]);

  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleteText, setDeleteText] = useState("");
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [launching, setLaunching] = useState(false);
  const [stopOpen, setStopOpen] = useState(false);
  const [stopping, setStopping] = useState(false);
  const [launchDirty, setLaunchDirty] = useState(false);
  const autoplayRef = useRef(false);

  const rawTab = searchParams.get("tab");
  const activeTab: TabValue = TAB_VALUES.includes(rawTab as TabValue)
    ? (rawTab as TabValue)
    : "overview";

  // При переходе на другую сборку сбрасываем локальное состояние модалок и автозапуска.
  useEffect(() => {
    autoplayRef.current = false;
    setDeleteOpen(false);
    setDeleteText("");
    setDeleteError(null);
    setStopOpen(false);
    setLaunchDirty(false);
  }, [instanceId]);

  const setTab = (tab: TabValue) => {
    if (activeTab === "launch" && tab !== "launch" && launchDirty) {
      const confirmed = window.confirm(
        "В настройках запуска есть несохранённые изменения. Перейти без сохранения?",
      );
      if (!confirmed) return;
    }
    if (tab !== "launch") setLaunchDirty(false);
    setSearchParams(
      (previous) => {
        const next = new URLSearchParams(previous);
        if (tab === "overview") next.delete("tab");
        else next.set("tab", tab);
        return next;
      },
      { replace: true },
    );
  };

  const instance = resource.data && resource.data.id === instanceId ? resource.data : null;
  const accounts = accountsResource.data;

  const handleUpdated = (updated: InstanceDetail) => {
    resource.setData(updated);
  };

  const handlePlay = async () => {
    if (!instance || launching || instance.running) return;
    setLaunching(true);
    try {
      await api.launchInstance(instance.id);
      push({
        tone: "success",
        title: "Игра запускается",
        description: "Логи игры откроются во вкладке «Консоль».",
      });
      setTab("console");
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      push({
        tone: "error",
        title: "Не удалось запустить игру",
        description: error.details ? `${error.message} (${error.details})` : error.message,
      });
    } finally {
      setLaunching(false);
    }
  };

  const handleStop = async () => {
    if (!instance || stopping) return;
    setStopping(true);
    try {
      await api.stopInstance(instance.id);
      push({
        tone: "info",
        title: "Игра останавливается",
        description: "Логи завершения появятся в консоли.",
      });
      setStopOpen(false);
      resource.reload();
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось остановить игру",
        description: toAppError(reason).message,
      });
    } finally {
      setStopping(false);
    }
  };

  useEffect(() => {
    if (!instance || searchParams.get("play") !== "1" || autoplayRef.current) return;
    autoplayRef.current = true;
    setSearchParams(
      (previous) => {
        const next = new URLSearchParams(previous);
        next.delete("play");
        return next;
      },
      { replace: true },
    );
    void handlePlay();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instance, searchParams]);

  const closeDelete = () => {
    if (deleting) return;
    setDeleteOpen(false);
    setDeleteText("");
    setDeleteError(null);
  };

  const handleDelete = async () => {
    if (!instance || deleteText !== instance.name) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      await api.deleteInstance(instance.id);
      push({
        tone: "success",
        title: "Сборка удалена",
        description: `«${instance.name}» и её файлы удалены с компьютера.`,
      });
      setDeleteOpen(false);
      navigate("/instances", { replace: true });
    } catch (reason) {
      const error = toAppError(reason);
      setDeleteError(error.message);
      push({ tone: "error", title: "Не удалось удалить сборку", description: error.message });
    } finally {
      setDeleting(false);
    }
  };

  if (resource.error && !instance) {
    return (
      <div>
        <Link
          to="/instances"
          className="mb-5 inline-flex items-center gap-1.5 rounded-md text-xs font-medium text-frost-muted transition-colors hover:text-sky-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
        >
          <ArrowLeft className="h-4 w-4" strokeWidth={2} aria-hidden="true" />
          Сборки
        </Link>
        <ErrorState
          title="Не удалось открыть сборку"
          error={resource.error}
          onRetry={resource.reload}
        />
        <div className="mt-4">
          <Button variant="secondary" icon={ArrowLeft} onClick={() => navigate("/instances")}>
            Вернуться к сборкам
          </Button>
        </div>
      </div>
    );
  }

  if (!instance) {
    return <InstancePageSkeleton />;
  }

  const dto = instance;
  // Показываем аккаунт, с которым сборка реально будет запущена (lastAccountId → глобальный активный).
  const activeAccount = findLaunchAccount(accounts, dto.lastAccountId);
  const loaderText =
    dto.loader.kind === "vanilla"
      ? loaderLabel(dto.loader.kind)
      : `${loaderLabel(dto.loader.kind)} ${dto.loader.version ?? ""}`.trim();
  const launchProgress =
    launching &&
    latest &&
    latest.kind === "launch" &&
    !["done", "error", "cancelled"].includes(latest.stage)
      ? latest
      : null;

  return (
    <div>
      <div className="mb-5">
        <Link
          to="/instances"
          className="inline-flex items-center gap-1.5 rounded-md text-xs font-medium text-frost-muted transition-colors hover:text-sky-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
        >
          <ArrowLeft className="h-4 w-4" strokeWidth={2} aria-hidden="true" />
          Сборки
        </Link>

        <div className="mt-3 flex flex-wrap items-start justify-between gap-5">
          <div className="flex min-w-0 items-start gap-4">
            <div
              className="flex h-14 w-14 shrink-0 items-center justify-center rounded-2xl border border-slate-800/80 bg-frost-card/80 text-xl font-semibold text-sky-300 backdrop-blur-xl"
              aria-hidden="true"
            >
              {monogram(dto.name)}
            </div>
            <div className="min-w-0">
              <h1 className="truncate text-2xl font-bold leading-8 tracking-tight text-frost-text">
                {dto.name}
              </h1>
              <div className="mt-2 flex flex-wrap items-center gap-2">
                <Badge tone="accent">Minecraft {dto.minecraftVersion}</Badge>
                <Badge>{loaderText}</Badge>
                {activeAccount ? (
                  <Badge tone="neutral" icon={UserRound}>
                    {activeAccount.username}
                  </Badge>
                ) : (
                  <Badge icon={UserRound}>Аккаунт не выбран</Badge>
                )}
              </div>
              <p className="mt-2 text-xs text-frost-muted">
                {dto.lastPlayedAt
                  ? `Последний запуск: ${formatDate(dto.lastPlayedAt)}`
                  : "Ещё не запускалась"}
                {dto.lastSession &&
                !dto.lastSession.stoppedByUser &&
                dto.lastSession.exitCode !== null &&
                dto.lastSession.exitCode !== 0 ? (
                  <span className="text-frost-danger"> · Завершился с ошибкой</span>
                ) : null}
                {dto.playtimeSeconds > 0 ? ` · В игре: ${formatPlaytime(dto.playtimeSeconds)}` : ""}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="secondary"
              size="icon"
              aria-label="Открыть папку сборки"
              title="Открыть папку сборки"
              onClick={() => openFolderSafe(instance.paths.gameDir, "папку сборки")}
            >
              <FolderOpen className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
            </Button>
            <Button
              variant="dangerGhost"
              size="icon"
              aria-label="Удалить сборку"
              title="Удалить сборку"
              onClick={() => {
                setDeleteText("");
                setDeleteError(null);
                setDeleteOpen(true);
              }}
            >
              <Trash2 className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
            </Button>
            {instance.running ? (
              <>
                <Button
                  variant="primary"
                  size="lg"
                  disabled
                  icon={Play}
                  loading={!instance.gameReady}
                  className="min-w-[164px]"
                >
                  {instance.gameReady ? "Игра запущена" : "Запуск игры…"}
                </Button>
                <Button
                  variant="danger"
                  size="lg"
                  icon={Square}
                  loading={stopping}
                  onClick={() => setStopOpen(true)}
                >
                  Остановить
                </Button>
              </>
            ) : (
              <Button
                variant="primary"
                size="lg"
                icon={Play}
                loading={launching}
                onClick={handlePlay}
                className="min-w-[164px]"
                title="Проверить файлы и запустить игру"
              >
                {launching ? "Подготовка…" : "Играть"}
              </Button>
            )}
          </div>
        </div>
      </div>

      {resource.error ? (
        <ErrorState
          error={resource.error}
          onRetry={resource.reload}
          title="Не удалось обновить данные сборки"
          className="mb-5"
        />
      ) : null}

      {launchProgress ? <TaskProgressView task={launchProgress} className="mb-5" /> : null}

      <Tabs
        tabs={TABS}
        value={activeTab}
        onChange={setTab}
        ariaLabel="Разделы сборки"
        idBase={tabsIdBase}
        className="mb-5"
      />

      <div {...tabPanelProps(tabsIdBase, activeTab)} className="focus-visible:outline-none">
        {activeTab === "overview" ? <OverviewTab instance={instance} accounts={accounts} /> : null}
        {activeTab === "mods" ? <ModsTab instance={instance} /> : null}
        {activeTab === "worlds" ? <WorldsBackupsTab instance={instance} /> : null}
        {activeTab === "launch" ? (
          <LaunchSettingsTab
            instance={instance}
            onUpdated={handleUpdated}
            onDirtyChange={setLaunchDirty}
          />
        ) : null}
        {activeTab === "console" ? <ConsoleTab instance={instance} /> : null}
      </div>

      <ConfirmDialog
        open={stopOpen}
        title="Остановить игру?"
        description="Игра будет закрыта принудительно. Несохранённый прогресс в мире может быть потерян."
        confirmLabel="Остановить игру"
        tone="danger"
        loading={stopping}
        onConfirm={handleStop}
        onClose={() => {
          if (!stopping) setStopOpen(false);
        }}
      />

      <ConfirmDialog
        open={deleteOpen}
        title="Удалить сборку?"
        description={
          <>
            Сборка «<span className="font-medium text-frost-text">{dto.name}</span>» и все её файлы, включая миры и
            настройки, будут удалены без возможности восстановления.
          </>
        }
        confirmLabel="Удалить навсегда"
        tone="danger"
        loading={deleting}
        confirmDisabled={deleteText !== dto.name}
        onConfirm={handleDelete}
        onClose={closeDelete}
      >
        <Field
          label={
            <>
              Для подтверждения введите название сборки:{" "}
              <span className="font-medium text-frost-text">{dto.name}</span>
            </>
          }
          htmlFor="delete-instance-from-page"
          error={deleteError}
          hint="Это действие необратимо."
        >
          <Input
            id="delete-instance-from-page"
            value={deleteText}
            onChange={(event) => {
              setDeleteText(event.target.value);
              if (deleteError) setDeleteError(null);
            }}
            autoComplete="off"
            spellCheck={false}
            autoFocus
            disabled={deleting}
            invalid={Boolean(deleteError)}
            placeholder={dto.name}
          />
        </Field>
      </ConfirmDialog>
    </div>
  );
}

function InstancePageSkeleton() {
  return (
    <div>
      <Skeleton className="h-3 w-20" />
      <div className="mt-4 flex flex-wrap items-start justify-between gap-5">
        <div className="flex items-start gap-4">
          <Skeleton className="h-14 w-14 rounded-2xl" />
          <div className="space-y-3">
            <Skeleton className="h-7 w-56" />
            <div className="flex gap-2">
              <Skeleton className="h-5 w-28 rounded-full" />
              <Skeleton className="h-5 w-20 rounded-full" />
            </div>
            <Skeleton className="h-3 w-44" />
          </div>
        </div>
        <div className="flex gap-2">
          <Skeleton className="h-9 w-9 rounded-xl" />
          <Skeleton className="h-9 w-9 rounded-xl" />
          <Skeleton className="h-11 w-40 rounded-xl" />
        </div>
      </div>
      <div className="mt-7 flex gap-5 border-b border-slate-800/80 pb-3">
        {Array.from({ length: 5 }).map((_, index) => (
          <Skeleton key={index} className="h-4 w-24" />
        ))}
      </div>
      <div className="mt-5 grid gap-5 xl:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)]">
        <Card className="space-y-4 p-5">
          <Skeleton className="h-5 w-44" />
          <Skeleton className="h-3 w-72 max-w-full" />
          {Array.from({ length: 4 }).map((_, index) => (
            <div key={index} className="flex items-center gap-3">
              <Skeleton className="h-8 w-8 rounded-lg" />
              <div className="flex-1 space-y-2">
                <Skeleton className="h-3.5 w-40" />
                <Skeleton className="h-3 w-64 max-w-full" />
              </div>
            </div>
          ))}
        </Card>
        <Card className="space-y-4 p-5">
          <Skeleton className="h-5 w-36" />
          {Array.from({ length: 5 }).map((_, index) => (
            <div key={index} className="flex justify-between gap-4">
              <Skeleton className="h-3 w-24" />
              <Skeleton className="h-4 w-42" />
            </div>
          ))}
        </Card>
      </div>
    </div>
  );
}
