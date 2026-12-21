import { memo, useCallback, useDeferredValue, useMemo, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  ChevronRight,
  Clock3,
  FolderInput,
  FolderOpen,
  Play,
  Plus,
  Search,
  SearchX,
  Timer,
  Trash2,
  UserPlus,
  UserRound,
  X,
} from "lucide-react";

import { PageHeader } from "../../components/layout/PageHeader";
import { Button } from "../../components/ui/Button";
import { Card } from "../../components/ui/Card";
import { ConfirmDialog } from "../../components/ui/ConfirmDialog";
import { EmptyState, ErrorState, Skeleton } from "../../components/ui/Feedback";
import { Field, Input } from "../../components/ui/Form";
import { useToast } from "../../components/ui/Toast";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import { useShellActions } from "../../hooks/useShellActions";
import { cn, formatDate, formatPlaytime, loaderLabel, monogram } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import type { AccountsView, InstanceDetail } from "../../lib/types";
import { AddOfflineModal } from "../accounts/AddOfflineModal";
import { CreateInstanceModal } from "./CreateInstanceModal";
import { ImportModal } from "./ImportModal";
import { QuickStart } from "./QuickStart";

export function InstancesPage() {
  const { push } = useToast();
  const { openFolderSafe } = useShellActions();
  const navigate = useNavigate();
  const resource = useResource(() => api.listInstances(), []);
  useDataChanged(["instances"], resource.reload);
  const accountsResource = useResource<AccountsView>(() => api.listAccounts(), []);
  useDataChanged(["accounts"], accountsResource.reload);

  const [search, setSearch] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [offlineOpen, setOfflineOpen] = useState(false);
  const [importPath, setImportPath] = useState<string | null>(null);
  const [importPicking, setImportPicking] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<InstanceDetail | null>(null);
  const [deleteText, setDeleteText] = useState("");
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);

  const instances = resource.data?.instances ?? [];
  const warnings = resource.data?.warnings ?? [];
  const accounts = accountsResource.data?.accounts ?? null;
  const needsAccount = accounts !== null && accounts.length === 0;
  const deferredSearch = useDeferredValue(search);

  const filtered = useMemo(() => {
    const query = deferredSearch.trim().toLowerCase();
    if (!query) return instances;
    return instances.filter((instance) =>
      [instance.name, instance.minecraftVersion, loaderLabel(instance.loader.kind)]
        .join(" ")
        .toLowerCase()
        .includes(query),
    );
  }, [instances, deferredSearch]);

  const openDelete = useCallback((instance: InstanceDetail) => {
    setDeleteTarget(instance);
    setDeleteText("");
    setDeleteError(null);
  }, []);

  const handleOpenFolder = useCallback(
    (instance: InstanceDetail) => {
      void openFolderSafe(instance.paths.gameDir, "папку сборки");
    },
    [openFolderSafe],
  );

  const handlePlayRequest = useCallback(
    (instance: InstanceDetail) => {
      navigate(
        instance.running
          ? `/instances/${instance.id}?tab=console`
          : `/instances/${instance.id}?play=1`,
      );
    },
    [navigate],
  );

  const closeDelete = () => {
    if (deleting) return;
    setDeleteTarget(null);
    setDeleteText("");
    setDeleteError(null);
  };

  const handleDelete = async () => {
    if (!deleteTarget || deleteText !== deleteTarget.name) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      await api.deleteInstance(deleteTarget.id);
      push({
        tone: "success",
        title: "Сборка удалена",
        description: `«${deleteTarget.name}» и её файлы удалены с компьютера.`,
      });
      setDeleteTarget(null);
      setDeleteText("");
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      setDeleteError(error.message);
      push({ tone: "error", title: "Не удалось удалить сборку", description: error.message });
    } finally {
      setDeleting(false);
    }
  };

  const handleCreated = (created: InstanceDetail) => {
    setCreateOpen(false);
    push({
      tone: "success",
      title: "Сборка создана",
      description: `«${created.name}» создана. Java и файлы игры подготовятся при первом запуске.`,
    });
    resource.reload();
  };

  const handlePickImport = async () => {
    if (importPicking) return;
    setImportPicking(true);
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: "Выберите папку сборки для импорта",
      });
      if (typeof selected === "string" && selected.trim()) {
        setImportPath(selected);
      }
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось открыть выбор папки",
        description: toAppError(reason).message,
      });
    } finally {
      setImportPicking(false);
    }
  };

  const handleImported = (created: InstanceDetail) => {
    setImportPath(null);
    push({
      tone: "success",
      title: "Сборка импортирована",
      description: `«${created.name}» создана. Файлы игры подготовятся при первом запуске.`,
    });
    resource.reload();
    navigate(`/instances/${created.id}`);
  };

  const showInitialLoading = resource.loading && !resource.data;

  return (
    <div>
      <PageHeader
        title="Сборки"
        description="Сборки Minecraft со своими модами, настройками, мирами и бэкапами."
        actions={
          <>
            <Button
              variant="secondary"
              icon={FolderInput}
              loading={importPicking}
              disabled={importPicking}
              onClick={() => void handlePickImport()}
              title="Импортировать сборку из папки"
            >
              Импорт
            </Button>
            <Button variant="primary" icon={Plus} onClick={() => setCreateOpen(true)}>
              Создать сборку
            </Button>
          </>
        }
      />

      {needsAccount ? (
        <div
          role="status"
          className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-sky-400/20 bg-sky-400/[0.06] px-4 py-3.5"
        >
          <div className="flex min-w-0 items-start gap-3">
            <span className="mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-sky-400/20 bg-sky-400/10 text-sky-300">
              <UserRound className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
            </span>
            <div className="min-w-0">
              <div className="text-sm font-medium text-frost-text">Введите ник для игры</div>
              <p className="mt-0.5 text-xs leading-relaxed text-frost-muted">
                Он нужен для запуска. Это локальный профиль без пароля и регистрации — займёт пару
                секунд.
              </p>
            </div>
          </div>
          <Button
            variant="primary"
            size="sm"
            icon={UserPlus}
            onClick={() => setOfflineOpen(true)}
          >
            Ввести ник
          </Button>
        </div>
      ) : null}

      {resource.error && resource.data ? (
        <ErrorState
          error={resource.error}
          onRetry={resource.reload}
          title="Не удалось обновить список сборок"
          className="mb-5"
        />
      ) : null}

      {warnings.length > 0 ? (
        <div
          role="status"
          className="mb-5 rounded-2xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-4 text-sm text-frost-warning"
        >
          <div className="flex items-start gap-2">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
            <div>
              <div className="font-medium">Некоторые сборки пропущены</div>
              <ul className="mt-1 list-inside list-disc space-y-0.5 text-xs leading-relaxed text-frost-warning/85">
                {warnings.map((warning, index) => (
                  <li key={`${index}-${warning}`}>{warning}</li>
                ))}
              </ul>
            </div>
          </div>
        </div>
      ) : null}

      {resource.error && !resource.data ? (
        <ErrorState error={resource.error} onRetry={resource.reload} />
      ) : showInitialLoading ? (
        <div className="grid gap-5 [grid-template-columns:repeat(auto-fill,minmax(320px,1fr))]">
          {Array.from({ length: 3 }).map((_, index) => (
            <Card key={index} className="p-5">
              <div className="flex items-start gap-3">
                <Skeleton className="h-12 w-12 rounded-2xl" />
                <div className="flex-1 space-y-3">
                  <Skeleton className="h-4 w-2/3" />
                  <div className="flex gap-2">
                    <Skeleton className="h-5 w-24 rounded-full" />
                    <Skeleton className="h-5 w-20 rounded-full" />
                  </div>
                </div>
              </div>
              <div className="mt-5 space-y-2">
                <Skeleton className="h-3 w-1/2" />
                <Skeleton className="h-3 w-1/3" />
              </div>
              <Skeleton className="mt-6 h-10 w-full rounded-xl" />
            </Card>
          ))}
        </div>
      ) : instances.length === 0 ? (
        <QuickStart hasAccount={accounts ? accounts.length > 0 : false} onCreateManual={() => setCreateOpen(true)} />
      ) : (
        <>
          <Card className="mb-5 flex flex-wrap items-center gap-3 px-4 py-3">
            <div className="relative min-w-[240px] flex-1 sm:max-w-md">
              <Search
                className="pointer-events-none absolute left-3 top-1/2 z-10 h-4 w-4 -translate-y-1/2 text-frost-muted"
                strokeWidth={1.9}
                aria-hidden="true"
              />
              <Input
                value={search}
                onChange={(event) => setSearch(event.target.value)}
                placeholder="Поиск по названию, версии или загрузчику…"
                className="pl-9 pr-9"
                aria-label="Поиск сборок"
                name="instances-search"
                autoComplete="off"
                spellCheck={false}
              />
              {search ? (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  className="absolute right-2.5 top-1/2 z-10 inline-flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-md text-frost-muted transition-colors hover:bg-white/[0.05] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  aria-label="Очистить поиск"
                >
                  <X className="h-4 w-4" strokeWidth={2} aria-hidden="true" />
                </button>
              ) : null}
            </div>
            <span className="ml-auto text-xs text-frost-muted">
              Показано {filtered.length} из {instances.length}
            </span>
          </Card>

          {filtered.length === 0 ? (
            <EmptyState
              compact
              icon={SearchX}
              title="Ничего не найдено"
              description={`По запросу «${search.trim()}» сборок нет. Попробуйте изменить название, версию или загрузчик.`}
              action={
                <Button variant="secondary" onClick={() => setSearch("")}>
                  Сбросить поиск
                </Button>
              }
            />
          ) : (
            <div className="grid gap-5 [grid-template-columns:repeat(auto-fill,minmax(320px,1fr))]">
              {filtered.map((instance) => (
                <InstanceCard
                  key={instance.id}
                  instance={instance}
                  onOpenFolder={handleOpenFolder}
                  onDelete={openDelete}
                  onPlay={handlePlayRequest}
                />
              ))}
            </div>
          )}
        </>
      )}

      <CreateInstanceModal open={createOpen} onClose={() => setCreateOpen(false)} onCreated={handleCreated} />

      <AddOfflineModal
        open={offlineOpen}
        onClose={() => setOfflineOpen(false)}
        onAdded={(view) => {
          accountsResource.setData(view);
          setOfflineOpen(false);
          push({
            tone: "success",
            title: "Ник сохранён",
            description: "Аккаунт выбран активным — можно запускать игру.",
          });
        }}
      />

      {importPath ? (
        <ImportModal
          path={importPath}
          onClose={() => setImportPath(null)}
          onImported={handleImported}
        />
      ) : null}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="Удалить сборку?"
        description={
          deleteTarget ? (
            <>
              Сборка «<span className="font-medium text-frost-text">{deleteTarget.name}</span>» и все её
              файлы, включая миры и настройки, будут удалены без возможности восстановления.
            </>
          ) : undefined
        }
        confirmLabel="Удалить навсегда"
        tone="danger"
        loading={deleting}
        confirmDisabled={!deleteTarget || deleteText !== deleteTarget.name}
        onConfirm={handleDelete}
        onClose={closeDelete}
      >
        {deleteTarget ? (
          <Field
            label={
              <>
                Для подтверждения введите название сборки:{" "}
                <span className="font-medium text-frost-text">{deleteTarget.name}</span>
              </>
            }
            htmlFor="delete-instance-confirm"
            error={deleteError}
            hint="Это действие необратимо."
          >
            <Input
              id="delete-instance-confirm"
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
              placeholder={deleteTarget.name}
            />
          </Field>
        ) : null}
      </ConfirmDialog>
    </div>
  );
}

interface InstanceCardProps {
  instance: InstanceDetail;
  onOpenFolder: (instance: InstanceDetail) => void;
  onDelete: (instance: InstanceDetail) => void;
  onPlay: (instance: InstanceDetail) => void;
}

const InstanceCard = memo(function InstanceCard({
  instance,
  onOpenFolder,
  onDelete,
  onPlay,
}: InstanceCardProps) {
  const title = instance.name;
  const loaderText =
    instance.loader.kind === "vanilla"
      ? loaderLabel(instance.loader.kind)
      : `${loaderLabel(instance.loader.kind)} ${instance.loader.version ?? ""}`.trim();
  const lastFailed = Boolean(
    instance.lastSession &&
      !instance.lastSession.stoppedByUser &&
      instance.lastSession.exitCode !== null &&
      instance.lastSession.exitCode !== 0,
  );
  const playLabel = instance.running
    ? instance.gameReady
      ? "Игра запущена"
      : "Запуск игры…"
    : "Играть";

  return (
    <Card className="group flex flex-col p-5 transition-[border-color,transform] duration-150 ease-out hover:-translate-y-px hover:border-sky-400/30">
      <div className="flex items-start gap-3">
        <div
          className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-base font-semibold text-sky-300"
          aria-hidden="true"
        >
          {monogram(instance.name)}
        </div>
        <div className="min-w-0 flex-1">
          <Link
            to={`/instances/${instance.id}`}
            className="block truncate rounded-md text-base font-semibold tracking-tight text-frost-text transition-colors hover:text-sky-300 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
            title={title}
          >
            {instance.name}
          </Link>
          <div className="mt-1 flex min-w-0 items-center gap-2 font-mono text-xs text-frost-muted">
            <span className="shrink-0 text-sky-300">Minecraft {instance.minecraftVersion}</span>
            <span aria-hidden="true" className="text-slate-600">
              /
            </span>
            <span className="truncate">{loaderText}</span>
          </div>
        </div>
        <Link
          to={`/instances/${instance.id}`}
          aria-label={`Открыть сборку ${instance.name}`}
          className="-mr-1 -mt-1 inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-frost-muted transition-colors hover:bg-white/[0.04] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
        >
          <ChevronRight className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
        </Link>
      </div>

      <div className="mt-4 space-y-2 text-xs text-frost-muted">
        <div className="flex items-center gap-2">
          {lastFailed ? (
            <AlertTriangle className="h-4 w-4 shrink-0 text-frost-danger" strokeWidth={1.9} aria-hidden="true" />
          ) : (
            <Clock3 className="h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
          )}
          <span className={cn("truncate", lastFailed && "text-frost-danger")}>
            {lastFailed
              ? "Последний запуск завершился с ошибкой"
              : instance.lastPlayedAt
                ? `Последний запуск: ${formatDate(instance.lastPlayedAt)}`
                : "Ещё не запускалась"}
          </span>
        </div>
        <div className="flex items-center gap-2">
          <Timer className="h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
          <span className="truncate tabular-nums">
            {instance.playtimeSeconds > 0
              ? `В игре: ${formatPlaytime(instance.playtimeSeconds)}`
              : "Время в игре: 0 мин"}
          </span>
        </div>
      </div>

      <div className="mt-5 flex items-center gap-2 border-t border-slate-800/60 pt-4">
        <span
          className="min-w-0 flex-1"
          title={
            instance.running
              ? instance.gameReady
                ? "Игра запущена — открыть консоль"
                : "Игра запускается — открыть консоль"
              : "Запустить игру"
          }
        >
          <Button
            variant="primary"
            icon={Play}
            className="w-full"
            onClick={() => onPlay(instance)}
            aria-label={
              instance.running
                ? instance.gameReady
                  ? "Игра запущена — открыть консоль"
                  : "Запуск игры — открыть консоль"
                : "Играть"
            }
          >
            {playLabel}
          </Button>
        </span>
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Открыть папку сборки ${instance.name}`}
          title="Открыть папку сборки"
          onClick={() => onOpenFolder(instance)}
        >
          <FolderOpen className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
        </Button>
        <Button
          variant="dangerGhost"
          size="icon"
          aria-label={`Удалить сборку ${instance.name}`}
          title="Удалить сборку"
          onClick={() => onDelete(instance)}
        >
          <Trash2 className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
        </Button>
      </div>
    </Card>
  );
});
