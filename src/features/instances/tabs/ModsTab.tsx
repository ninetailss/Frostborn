import { useDeferredValue, useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  CheckCircle2,
  FolderOpen,
  Image,
  Package,
  PackageOpen,
  Plus,
  RefreshCw,
  Search,
  Sparkles,
  Trash2,
  type LucideIcon,
} from "lucide-react";

import { Button } from "../../../components/ui/Button";
import { Card, CardHeader } from "../../../components/ui/Card";
import { ConfirmDialog } from "../../../components/ui/ConfirmDialog";
import { Badge, EmptyState, ErrorState, Skeleton, StatusPill } from "../../../components/ui/Feedback";
import { Input } from "../../../components/ui/Form";
import { TaskProgressView } from "../../../components/ui/TaskProgressView";
import { useToast } from "../../../components/ui/Toast";
import { useTaskProgress } from "../../../context/TaskProgressContext";
import { useDataChanged } from "../../../hooks/useDataChanged";
import { useResource } from "../../../hooks/useResource";
import { useShellActions } from "../../../hooks/useShellActions";
import { cn, formatBytes } from "../../../lib/format";
import { api, toAppError } from "../../../lib/ipc";
import type {
  CatalogSource,
  InstalledFile,
  InstanceDetail,
  ModUpdatesResult,
} from "../../../lib/types";

type ModSection = "mods" | "resourcepacks" | "shaders";

const SECTIONS: Array<{ value: ModSection; label: string; icon: LucideIcon }> = [
  { value: "mods", label: "Моды", icon: Package },
  { value: "resourcepacks", label: "Ресурспаки", icon: Image },
  { value: "shaders", label: "Шейдеры", icon: Sparkles },
];

const EMPTY_COPY: Record<ModSection, { title: string; description: string }> = {
  mods: {
    title: "Установленных модов пока нет",
    description:
      "Установите моды из каталога кнопкой «Добавить моды» или положите .jar в папку mods.",
  },
  resourcepacks: {
    title: "Ресурспаков пока нет",
    description: "Установите ресурспак из каталога или добавьте его в папку resourcepacks.",
  },
  shaders: {
    title: "Шейдеров пока нет",
    description: "Установите шейдер из каталога или добавьте его в папку shaderpacks.",
  },
};

function sourceLabel(source: CatalogSource): string {
  return source === "modrinth" ? "Modrinth" : "CurseForge";
}

export function ModsTab({ instance }: { instance: InstanceDetail }) {
  const { openFolderSafe } = useShellActions();
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const navigate = useNavigate();
  const resource = useResource(() => api.catalogListInstalled(instance.id), [instance.id]);
  useDataChanged(["mods", "instances"], resource.reload);

  const [section, setSection] = useState<ModSection>("mods");
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<InstalledFile | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  const [updatesResult, setUpdatesResult] = useState<ModUpdatesResult | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [selectedUpdates, setSelectedUpdates] = useState<string[]>([]);
  const [applyTaskId, setApplyTaskId] = useState<string | null>(null);
  const [applying, setApplying] = useState(false);
  const [cancellingApply, setCancellingApply] = useState(false);

  const files = resource.data ?? [];
  const initialLoading = resource.loading && !resource.data;
  const actionsLocked = Boolean(busyKey) || deleting || instance.running;
  const applyProgress = applyTaskId ? tasks[applyTaskId] : undefined;

  useEffect(() => {
    setSearch("");
    setDeleteTarget(null);
    setDeleteError(null);
    setUpdatesResult(null);
    setSelectedUpdates([]);
    setApplying(false);
    setApplyTaskId(null);
  }, [instance.id]);

  const counts = useMemo(() => {
    const result: Record<ModSection, number> = { mods: 0, resourcepacks: 0, shaders: 0 };
    for (const file of files) {
      if (file.relativeDir === "mods") result.mods += 1;
      else if (file.relativeDir === "resourcepacks") result.resourcepacks += 1;
      else if (file.relativeDir === "shaderpacks") result.shaders += 1;
    }
    return result;
  }, [files]);

  const filtered = useMemo(() => {
    const dir = section === "shaders" ? "shaderpacks" : section;
    const query = deferredSearch.trim().toLowerCase();
    return files.filter((file) => {
      if (file.relativeDir !== dir) return false;
      if (!query) return true;
      return [
        file.fileName,
        file.displayName ?? "",
        file.projectId ?? "",
        file.versionNumber ?? "",
        file.source ?? "",
      ]
        .join(" ")
        .toLowerCase()
        .includes(query);
    });
  }, [files, section, deferredSearch]);

  const handleToggle = async (file: InstalledFile, enabled: boolean) => {
    if (actionsLocked) return;
    const key = `${file.relativeDir}:${file.fileName}`;
    setBusyKey(key);
    try {
      const updated = await api.catalogSetFileEnabled(
        instance.id,
        file.relativeDir,
        file.fileName,
        enabled,
      );
      const currentFiles = resource.data ?? files;
      resource.setData(
        currentFiles.map((item) =>
          item.relativeDir === file.relativeDir && item.fileName === file.fileName ? updated : item,
        ),
      );
      setUpdatesResult((previous) => {
        if (!previous) return previous;
        return {
          ...previous,
          updates: previous.updates.map((update) =>
            update.fileName === file.fileName
              ? { ...update, fileName: updated.fileName, enabled: updated.enabled }
              : update,
          ),
        };
      });
      setSelectedUpdates((previous) =>
        previous.map((name) => (name === file.fileName ? updated.fileName : name)),
      );
      push({
        tone: "success",
        title: enabled ? "Мод включён" : "Мод отключён",
        description: enabled
          ? "Мод будет загружен при следующем запуске."
          : "Мод не будет загружен при следующем запуске.",
      });
    } catch (reason) {
      const error = toAppError(reason);
      push({ tone: "error", title: "Не удалось переключить мод", description: error.message });
    } finally {
      setBusyKey(null);
    }
  };

  const openDelete = (file: InstalledFile) => {
    setDeleteTarget(file);
    setDeleteError(null);
  };

  const closeDelete = () => {
    if (deleting) return;
    setDeleteTarget(null);
    setDeleteError(null);
  };

  const handleDelete = async () => {
    if (!deleteTarget || deleting) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      const target = deleteTarget;
      await api.catalogDeleteFile(instance.id, target.relativeDir, target.fileName);
      push({
        tone: "success",
        title: "Файл удалён",
        description: `${target.fileName} удалён из сборки «${instance.name}».`,
      });
      setUpdatesResult((previous) =>
        previous
          ? {
              ...previous,
              updates: previous.updates.filter((update) => update.fileName !== target.fileName),
            }
          : previous,
      );
      setSelectedUpdates((previous) => previous.filter((name) => name !== target.fileName));
      setDeleteTarget(null);
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      setDeleteError(error.message);
      push({ tone: "error", title: "Не удалось удалить файл", description: error.message });
    } finally {
      setDeleting(false);
    }
  };

  const handleCheckUpdates = async () => {
    if (checkingUpdates || applying) return;
    setCheckingUpdates(true);
    try {
      const result = await api.catalogCheckModUpdates(instance.id);
      setUpdatesResult(result);
      // Выбор по умолчанию — только для свежего результата проверки; последующие изменения
      // (применение части обновлений, удаление, переключение) не сбрасывают галочки.
      setSelectedUpdates(result.updates.map((update) => update.fileName));
      push({
        tone: "info",
        title: "Проверка обновлений завершена",
        description: `Проверено файлов: ${result.checked} · доступно обновлений: ${result.updates.length}.`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      push({
        tone: "error",
        title: "Не удалось проверить обновления",
        description: error.details ? `${error.message} (${error.details})` : error.message,
      });
    } finally {
      setCheckingUpdates(false);
    }
  };

  const toggleUpdateSelection = (fileName: string) => {
    setSelectedUpdates((previous) =>
      previous.includes(fileName)
        ? previous.filter((name) => name !== fileName)
        : [...previous, fileName],
    );
  };

  const cancelApply = async () => {
    if (!applyTaskId || cancellingApply) return;
    setCancellingApply(true);
    try {
      await api.cancelTask(applyTaskId);
    } catch {
      setCancellingApply(false);
    }
  };

  const handleApplyUpdates = async () => {
    if (applying || selectedUpdates.length === 0) return;
    const taskId = crypto.randomUUID();
    setApplying(true);
    setApplyTaskId(taskId);
    setCancellingApply(false);
    try {
      const results = await api.catalogApplyModUpdates(instance.id, selectedUpdates, taskId);
      const succeeded = new Set(results.filter((item) => item.success).map((item) => item.fileName));
      const failed = results.filter((item) => !item.success);
      if (failed.length === 0) {
        push({
          tone: "success",
          title: "Обновления установлены",
          description: `Обновлено модов: ${succeeded.size}.`,
        });
      } else {
        push({
          tone: "error",
          title: succeeded.size > 0 ? "Часть обновлений не установлена" : "Не удалось установить обновления",
          description: `${failed[0].fileName}: ${failed[0].error ?? "неизвестная ошибка"}`,
        });
      }
      setUpdatesResult((previous) =>
        previous
          ? { ...previous, updates: previous.updates.filter((update) => !succeeded.has(update.fileName)) }
          : previous,
      );
      setSelectedUpdates((previous) => previous.filter((name) => !succeeded.has(name)));
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Применение обновлений отменено" });
      } else {
        push({
          tone: "error",
          title: "Не удалось применить обновления",
          description: error.details ? `${error.message} (${error.details})` : error.message,
        });
      }
    } finally {
      setApplying(false);
      setApplyTaskId(null);
      setCancellingApply(false);
    }
  };

  return (
    <div className="space-y-5">
      {instance.running ? (
        <div className="rounded-2xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
          Игра запущена. Управление модами недоступно до остановки игры.
        </div>
      ) : null}

      <Card className="p-5">
        <CardHeader
          icon={Package}
          title="Установленные файлы"
          description="Моды, ресурспаки и шейдеры сборки."
          action={
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                icon={FolderOpen}
                onClick={() => openFolderSafe(instance.paths.modsDir, "папку mods")}
              >
                Открыть папку mods
              </Button>
              <Button
                variant="secondary"
                size="sm"
                icon={RefreshCw}
                loading={checkingUpdates}
                disabled={checkingUpdates || applying || instance.running}
                onClick={() => void handleCheckUpdates()}
                title="Проверить обновления всех модов в каталогах"
              >
                Проверить обновления
              </Button>
              <Button
                variant="primary"
                size="sm"
                icon={Plus}
                onClick={() => navigate(`/catalog?instance=${instance.id}`)}
              >
                Добавить моды
              </Button>
            </div>
          }
        />

        <div className="mt-5 flex flex-wrap items-center gap-2">
          <div
            role="group"
            aria-label="Категория установленных файлов"
            className="inline-flex rounded-xl border border-slate-800/80 bg-frost-bg/50 p-1"
          >
            {SECTIONS.map((item) => {
              const Icon = item.icon;
              const active = section === item.value;
              return (
                <button
                  key={item.value}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setSection(item.value)}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70",
                    active
                      ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
                      : "border-transparent text-frost-muted hover:text-frost-text",
                  )}
                >
                  <Icon className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                  {item.label}
                  <span className="rounded-md bg-frost-bg/60 px-1.5 text-xs text-frost-muted">
                    {counts[item.value]}
                  </span>
                </button>
              );
            })}
          </div>

          <div className="relative min-w-[220px] flex-1 sm:max-w-xs">
            <Search
              className="pointer-events-none absolute left-3 top-1/2 z-10 h-4 w-4 -translate-y-1/2 text-frost-muted"
              strokeWidth={1.9}
              aria-hidden="true"
            />
            <Input
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              placeholder="Поиск по имени файла, проекту или версии…"
              className="h-9 pl-9 text-xs"
              aria-label="Поиск по установленным файлам"
              name="mods-search"
              autoComplete="off"
              spellCheck={false}
            />
          </div>

          {files.length > 0 ? (
            <span className="ml-auto inline-flex items-center gap-1.5 text-xs text-frost-muted">
              <PackageOpen className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
              Показано: {filtered.length} из {counts[section]}
            </span>
          ) : null}
        </div>

        {resource.error && !resource.data ? (
          <div className="mt-4">
            <ErrorState
              error={resource.error}
              onRetry={resource.reload}
              title="Не удалось загрузить установленные файлы"
            />
          </div>
        ) : resource.error && resource.data ? (
          <div className="mt-4">
            <ErrorState
              error={resource.error}
              onRetry={resource.reload}
              title="Не удалось обновить список файлов"
            />
          </div>
        ) : (
          <div className="mt-4 overflow-x-auto rounded-xl border border-slate-800/70">
            <table className="w-full min-w-[820px] border-collapse text-left">
              <thead className="bg-frost-sidebar/60 text-xs font-medium uppercase tracking-wider text-frost-muted">
                <tr>
                  <th scope="col" className="px-4 py-3 font-medium">Файл</th>
                  <th scope="col" className="px-4 py-3 font-medium">Размер</th>
                  <th scope="col" className="px-4 py-3 font-medium">Версия</th>
                  <th scope="col" className="px-4 py-3 font-medium">Источник</th>
                  <th scope="col" className="px-4 py-3 font-medium">Состояние</th>
                  <th scope="col" className="px-4 py-3 text-right font-medium">Действия</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-slate-800/60">
                {initialLoading ? (
                  Array.from({ length: 3 }).map((_, index) => (
                    <tr key={index}>
                      <td colSpan={6} className="px-4 py-4">
                        <div className="flex items-center gap-3">
                          <Skeleton className="h-4 w-56" />
                          <Skeleton className="ml-auto h-4 w-20" />
                        </div>
                      </td>
                    </tr>
                  ))
                ) : filtered.length === 0 ? (
                  <tr>
                    <td colSpan={6} className="px-4 py-4">
                      <EmptyState
                        compact
                        icon={PackageOpen}
                        title={
                          files.some((file) =>
                            file.relativeDir === (section === "shaders" ? "shaderpacks" : section),
                          ) && search.trim()
                            ? "Ничего не найдено"
                            : EMPTY_COPY[section].title
                        }
                        description={
                          files.some((file) =>
                            file.relativeDir === (section === "shaders" ? "shaderpacks" : section),
                          ) && search.trim()
                            ? `По запросу «${search.trim()}» файлов нет. Измените запрос или очистите поиск.`
                            : EMPTY_COPY[section].description
                        }
                        className="border-0 bg-transparent"
                      />
                    </td>
                  </tr>
                ) : (
                  filtered.map((file) => {
                    const rowKey = `${file.relativeDir}:${file.fileName}`;
                    const rowBusy = busyKey === rowKey;
                    const displayName = file.displayName?.trim() || null;
                    const title = displayName ?? file.fileName;
                    return (
                      <tr key={rowKey} className="transition-colors hover:bg-sky-400/[0.04]">
                        <td className="px-4 py-3">
                          <div className="flex min-w-0 items-center gap-2">
                            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-slate-800/80 bg-frost-bg/50 text-sky-300">
                              {file.isDirectory ? (
                                <FolderOpen className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                              ) : (
                                <Package className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                              )}
                            </span>
                            <div className="min-w-0">
                              <div
                                className={cn(
                                  "max-w-[300px] truncate text-sm font-medium",
                                  file.enabled ? "text-frost-text" : "text-frost-muted",
                                )}
                                title={title}
                              >
                                {title}
                              </div>
                              {displayName ? (
                                <div
                                  className="max-w-[300px] truncate font-mono text-[11px] leading-4 text-frost-muted"
                                  title={file.fileName}
                                >
                                  {file.fileName}
                                </div>
                              ) : (
                                <div className="text-xs text-frost-muted">
                                  {file.isDirectory
                                    ? "Папка"
                                    : file.projectId
                                      ? "Из каталога"
                                      : "Установлен вручную"}
                                </div>
                              )}
                            </div>
                          </div>
                        </td>
                        <td className="whitespace-nowrap px-4 py-3 text-xs text-frost-muted">
                          {formatBytes(file.sizeBytes)}
                        </td>
                        <td className="px-4 py-3 text-xs text-frost-muted">
                          {file.versionNumber ?? "—"}
                        </td>
                        <td className="px-4 py-3">
                          {file.source ? (
                            <Badge tone="neutral">{sourceLabel(file.source)}</Badge>
                          ) : (
                            <span className="text-xs text-frost-muted">Вручную</span>
                          )}
                        </td>
                        <td className="px-4 py-3">
                          {file.relativeDir === "mods" && !file.isDirectory ? (
                            <div className="flex items-center gap-2">
                              <button
                                type="button"
                                role="switch"
                                aria-checked={file.enabled}
                                aria-label={
                                  file.enabled
                                    ? `Отключить мод ${file.fileName}`
                                    : `Включить мод ${file.fileName}`
                                }
                                title={
                                  instance.running
                                    ? "Игра запущена — переключение недоступно"
                                    : file.enabled
                                      ? "Отключить мод"
                                      : "Включить мод"
                                }
                                disabled={actionsLocked || rowBusy}
                                onClick={() => void handleToggle(file, !file.enabled)}
                                className={cn(
                                  "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-50",
                                  file.enabled
                                    ? "border-sky-400/50 bg-frost-accent"
                                    : "border-slate-700 bg-slate-800",
                                )}
                              >
                                <span
                                  aria-hidden="true"
                                  className={cn(
                                    "inline-block h-3.5 w-3.5 rounded-full shadow-sm transition-transform duration-150",
                                    file.enabled
                                      ? "translate-x-[18px] bg-frost-bg"
                                      : "translate-x-0.5 bg-slate-300",
                                  )}
                                />
                              </button>
                              <span
                                className={cn(
                                  "text-xs",
                                  file.enabled ? "text-frost-text" : "text-frost-muted",
                                )}
                              >
                                {file.enabled ? "Включён" : "Отключён"}
                              </span>
                            </div>
                          ) : (
                            <StatusPill tone="neutral">Установлен</StatusPill>
                          )}
                        </td>
                        <td className="px-4 py-3 text-right">
                          <Button
                            variant="dangerGhost"
                            size="iconSm"
                            aria-label={`Удалить ${file.fileName}`}
                            title="Удалить файл из сборки"
                            disabled={actionsLocked}
                            onClick={() => openDelete(file)}
                          >
                            <Trash2 className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                          </Button>
                        </td>
                      </tr>
                    );
                  })
                )}
              </tbody>
            </table>
          </div>
        )}
      </Card>

      {updatesResult ? (
        updatesResult.updates.length > 0 ? (
          <Card className="p-5">
            <CardHeader
              icon={RefreshCw}
              title="Доступные обновления"
              description={`Найдено обновлений: ${updatesResult.updates.length}. Отключённые моды после обновления останутся отключёнными.`}
              action={
                <Button
                  variant="primary"
                  size="sm"
                  icon={RefreshCw}
                  loading={applying}
                  disabled={selectedUpdates.length === 0 || applying || instance.running}
                  onClick={() => void handleApplyUpdates()}
                >
                  Обновить выбранные ({selectedUpdates.length})
                </Button>
              }
            />
            <div className="mt-4 space-y-2">
              {updatesResult.updates.map((update) => {
                const checked = selectedUpdates.includes(update.fileName);
                return (
                  <label
                    key={update.fileName}
                    className={cn(
                      "flex cursor-pointer flex-wrap items-start gap-3 rounded-xl border px-4 py-3 transition-colors",
                      checked
                        ? "border-sky-400/25 bg-sky-400/[0.05]"
                        : "border-slate-800/80 bg-frost-bg/30 hover:border-sky-400/20",
                    )}
                  >
                    <input
                      type="checkbox"
                      name="mod-update"
                      checked={checked}
                      disabled={applying}
                      onChange={() => toggleUpdateSelection(update.fileName)}
                      className="mt-0.5 h-4 w-4 shrink-0 accent-sky-400"
                      aria-label={`Выбрать обновление ${update.projectTitle}`}
                    />
                    <div className="min-w-0 flex-1 basis-56">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-sm font-medium text-frost-text">
                          {update.projectTitle}
                        </span>
                        <Badge tone="neutral">{sourceLabel(update.source)}</Badge>
                        {!update.enabled ? <Badge tone="warning">Останется отключённым</Badge> : null}
                      </div>
                      <div className="mt-1 text-xs text-frost-muted">
                        {update.currentVersion} → <span className="text-frost-text">{update.latestVersion}</span>
                      </div>
                    </div>
                    {update.size !== null ? (
                      <span className="shrink-0 pt-0.5 text-xs text-frost-muted">
                        {formatBytes(update.size)}
                      </span>
                    ) : null}
                  </label>
                );
              })}
            </div>
            {applyProgress && applying ? (
              <TaskProgressView
                task={applyProgress}
                className="mt-4"
                onCancel={cancelApply}
                cancelling={cancellingApply}
              />
            ) : null}
          </Card>
        ) : (
          <div className="flex flex-wrap items-center justify-between gap-2 rounded-2xl border border-slate-800/80 bg-frost-card/60 px-4 py-3 text-xs text-frost-muted">
            <span className="inline-flex items-center gap-2">
              <CheckCircle2 className="h-4 w-4 shrink-0 text-frost-success" strokeWidth={1.9} aria-hidden="true" />
              <span>
                Обновлений не найдено. Проверено файлов: {updatesResult.checked}.
              </span>
            </span>
            <Button variant="ghost" size="sm" onClick={() => setUpdatesResult(null)}>
              Скрыть
            </Button>
          </div>
        )
      ) : null}

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="Удалить файл из сборки?"
        description={
          deleteTarget ? (
            <>
              Файл{" "}
              <span className="font-medium text-frost-text">{deleteTarget.fileName}</span>{" "}
              будет удалён из сборки «{instance.name}» без возможности восстановления.
            </>
          ) : undefined
        }
        confirmLabel="Удалить файл"
        tone="danger"
        loading={deleting}
        onConfirm={() => void handleDelete()}
        onClose={closeDelete}
      >
        {deleteError ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {deleteError}
          </div>
        ) : null}
      </ConfirmDialog>
    </div>
  );
}
