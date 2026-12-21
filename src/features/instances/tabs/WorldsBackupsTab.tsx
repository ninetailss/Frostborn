import { useState } from "react";
import {
  Archive,
  FolderOpen,
  Globe2,
  History,
  RotateCcw,
  Trash2,
} from "lucide-react";

import { Button } from "../../../components/ui/Button";
import { Card, CardHeader } from "../../../components/ui/Card";
import { ConfirmDialog } from "../../../components/ui/ConfirmDialog";
import { Badge, EmptyState, ErrorState, Skeleton } from "../../../components/ui/Feedback";
import { TaskProgressView } from "../../../components/ui/TaskProgressView";
import { useToast } from "../../../components/ui/Toast";
import { useTaskProgress } from "../../../context/TaskProgressContext";
import { useDataChanged } from "../../../hooks/useDataChanged";
import { useResource } from "../../../hooks/useResource";
import { useShellActions } from "../../../hooks/useShellActions";
import {
  backupTriggerLabel,
  formatBytes,
  formatDate,
  pluralize,
} from "../../../lib/format";
import { api, toAppError } from "../../../lib/ipc";
import type { InstanceDetail, WorldBackup } from "../../../lib/types";

export function WorldsBackupsTab({ instance }: { instance: InstanceDetail }) {
  const { openFolderSafe } = useShellActions();
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const resource = useResource(
    async () => {
      const [worlds, backups] = await Promise.all([
        api.listWorlds(instance.id),
        api.listWorldBackups(instance.id),
      ]);
      return { worlds, backups };
    },
    [instance.id],
  );
  useDataChanged(["backups", "instances"], resource.reload);

  const [busy, setBusy] = useState<"create" | "restore" | "delete" | null>(null);
  const [createTarget, setCreateTarget] = useState<string | null>(null);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [restoreTarget, setRestoreTarget] = useState<WorldBackup | null>(null);
  const [restoreError, setRestoreError] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<WorldBackup | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  const progress = taskId ? tasks[taskId] : undefined;
  const worlds = resource.data?.worlds ?? [];
  const backups = resource.data?.backups ?? [];
  const initialLoading = resource.loading && !resource.data;
  const actionsLocked = busy !== null || instance.running;

  const handleCreate = async (worldName: string | null) => {
    if (busy) return;
    const nextTaskId = crypto.randomUUID();
    setBusy("create");
    setCreateTarget(worldName ?? "__all__");
    setTaskId(nextTaskId);
    try {
      const created = await api.createWorldBackup(instance.id, worldName, nextTaskId);
      if (created.length === 0) {
        push({
          tone: "info",
          title: "Миров для бэкапа нет",
          description: "В этой сборке пока нет миров.",
        });
      } else {
        push({
          tone: "success",
          title: "Резервные копии созданы",
          description: `Создано копий: ${created.length} (${created.map((item) => item.worldName).join(", ")}).`,
        });
      }
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      push({
        tone: "error",
        title: "Не удалось создать бэкап",
        description: error.details ? `${error.message} (${error.details})` : error.message,
      });
    } finally {
      setBusy(null);
      setCreateTarget(null);
      setTaskId(null);
    }
  };

  const openRestore = (backup: WorldBackup) => {
    setRestoreTarget(backup);
    setRestoreError(null);
  };

  const handleRestore = async () => {
    if (!restoreTarget || busy) return;
    const nextTaskId = crypto.randomUUID();
    setBusy("restore");
    setTaskId(nextTaskId);
    setRestoreError(null);
    try {
      const report = await api.restoreWorldBackup(instance.id, restoreTarget.id, nextTaskId);
      push({
        tone: "success",
        title: "Мир восстановлен",
        description: `«${report.worldName}»: файлов ${report.filesRestored} (${formatBytes(report.bytesRestored)}).${
          report.preRestoreBackupId ? " Текущее состояние сохранено в отдельный бэкап." : ""
        }`,
      });
      setRestoreTarget(null);
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      const message = error.details ? `${error.message} (${error.details})` : error.message;
      setRestoreError(message);
      push({ tone: "error", title: "Не удалось восстановить мир", description: error.message });
    } finally {
      setBusy(null);
      setTaskId(null);
    }
  };

  const openDelete = (backup: WorldBackup) => {
    setDeleteTarget(backup);
    setDeleteError(null);
  };

  const handleDelete = async () => {
    if (!deleteTarget || busy) return;
    setBusy("delete");
    setDeleteError(null);
    try {
      await api.deleteWorldBackup(instance.id, deleteTarget.id);
      push({
        tone: "success",
        title: "Бэкап удалён",
        description: `«${deleteTarget.worldName}» удалён.`,
      });
      setDeleteTarget(null);
      resource.reload();
    } catch (reason) {
      const error = toAppError(reason);
      setDeleteError(error.message);
      push({ tone: "error", title: "Не удалось удалить бэкап", description: error.message });
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="space-y-5">
      {instance.running ? (
        <div className="rounded-2xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
          Игра запущена. Бэкапы и восстановление миров недоступны до остановки игры.
        </div>
      ) : null}

      {resource.error ? (
        <ErrorState
          error={resource.error}
          onRetry={resource.reload}
          title="Не удалось загрузить миры и бэкапы"
        />
      ) : null}

      <div className="grid gap-5 xl:grid-cols-2">
        <Card className="p-5">
          <CardHeader
            icon={Globe2}
            title="Миры"
            description="Миры этой сборки. Для каждого мира можно создать резервную копию."
            action={
              <div className="flex flex-wrap items-center gap-2">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={Archive}
                  loading={busy === "create" && createTarget === "__all__"}
                  disabled={actionsLocked || initialLoading || worlds.length === 0}
                  onClick={() => void handleCreate(null)}
                  title="Создать бэкап всех миров"
                >
                  Создать бэкап
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  icon={FolderOpen}
                  onClick={() => openFolderSafe(instance.paths.savesDir, "папку миров")}
                >
                  Открыть папку миров
                </Button>
              </div>
            }
          />

          <div className="mt-5">
            {initialLoading ? (
              <div className="space-y-3">
                {Array.from({ length: 3 }).map((_, index) => (
                  <div key={index} className="flex items-center justify-between gap-3 rounded-xl border border-slate-800/80 p-4">
                    <div className="space-y-2">
                      <Skeleton className="h-4 w-40" />
                      <Skeleton className="h-3 w-56" />
                    </div>
                    <Skeleton className="h-8 w-24 rounded-xl" />
                  </div>
                ))}
              </div>
            ) : worlds.length === 0 ? (
              <EmptyState
                icon={Globe2}
                title="В этой сборке пока нет миров"
                description="Запустите игру и создайте мир — он появится здесь."
                className="border-0 bg-transparent"
              />
            ) : (
              <ul className="space-y-3">
                {worlds.map((world) => (
                  <li
                    key={world.name}
                    className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800/80 bg-frost-bg/30 px-4 py-3"
                  >
                    <div className="min-w-0 flex-1 basis-48">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-sm font-medium text-frost-text" title={world.name}>
                          {world.name}
                        </span>
                        {world.backupCount > 0 ? (
                          <Badge tone="accent">
                            {world.backupCount}{" "}
                            {pluralize(world.backupCount, ["бэкап", "бэкапа", "бэкапов"])}
                          </Badge>
                        ) : null}
                      </div>
                      <div className="mt-1 text-xs text-frost-muted">
                        {formatBytes(world.sizeBytes)} · изменён {formatDate(world.modifiedAt)}
                      </div>
                    </div>
                    <Button
                      variant="secondary"
                      size="sm"
                      icon={Archive}
                      loading={busy === "create" && createTarget === world.name}
                      disabled={actionsLocked}
                      onClick={() => void handleCreate(world.name)}
                    >
                      Бэкап
                    </Button>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Card>

        <Card className="p-5">
          <CardHeader
            icon={Archive}
            title="Бэкапы миров"
            description="Резервные копии миров: ручные и автоматические."
            action={
              <Button
                variant="ghost"
                size="sm"
                icon={FolderOpen}
                onClick={() => openFolderSafe(instance.paths.backupsDir, "папку бэкапов")}
              >
                Открыть папку
              </Button>
            }
          />

          <div className="mt-5">
            {initialLoading ? (
              <div className="space-y-3">
                {Array.from({ length: 3 }).map((_, index) => (
                  <div key={index} className="flex items-center justify-between gap-3 rounded-xl border border-slate-800/80 p-4">
                    <div className="space-y-2">
                      <Skeleton className="h-4 w-44" />
                      <Skeleton className="h-3 w-52" />
                    </div>
                    <Skeleton className="h-8 w-28 rounded-xl" />
                  </div>
                ))}
              </div>
            ) : backups.length === 0 ? (
              <EmptyState
                icon={History}
                title="Бэкапов пока нет"
                description="Создайте копию кнопкой слева или запустите игру — при включённом авто-бэкапе копии появятся здесь."
                className="border-0 bg-transparent"
              />
            ) : (
              <ul className="max-h-[430px] space-y-3 overflow-y-auto pr-1">
                {backups.map((backup) => (
                  <li
                    key={backup.id}
                    className="rounded-xl border border-slate-800/80 bg-frost-bg/30 px-4 py-3"
                  >
                    <div className="flex flex-wrap items-start justify-between gap-3">
                      <div className="min-w-0 flex-1 basis-48">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="truncate text-sm font-medium text-frost-text" title={backup.worldName}>
                            {backup.worldName}
                          </span>
                          <Badge tone={backup.trigger === "manual" ? "accent" : "neutral"}>
                            {backupTriggerLabel(backup.trigger)}
                          </Badge>
                        </div>
                        <div className="mt-1 text-xs text-frost-muted">
                          {formatDate(backup.createdAt)} · {formatBytes(backup.totalBytes)} · файлов:{" "}
                          {backup.fileCount}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        <Button
                          variant="secondary"
                          size="sm"
                          icon={RotateCcw}
                          disabled={actionsLocked}
                          onClick={() => openRestore(backup)}
                        >
                          Восстановить
                        </Button>
                        <Button
                          variant="dangerGhost"
                          size="iconSm"
                          aria-label={`Удалить бэкап мира ${backup.worldName}`}
                          title="Удалить бэкап"
                          disabled={actionsLocked}
                          onClick={() => openDelete(backup)}
                        >
                          <Trash2 className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                        </Button>
                      </div>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </Card>
      </div>

      {progress && (busy === "create" || busy === "restore") ? (
        <TaskProgressView task={progress} />
      ) : null}

      <ConfirmDialog
        open={Boolean(restoreTarget)}
        title="Восстановить мир из бэкапа?"
        description={
          restoreTarget ? (
            <>
              Текущее содержимое мира «
              <span className="font-medium text-frost-text">{restoreTarget.worldName}</span>» будет
              заменено копией от {formatDate(restoreTarget.createdAt)} (
              {formatBytes(restoreTarget.totalBytes)}). Перед заменой текущее состояние сохранится в
              отдельный бэкап.
            </>
          ) : undefined
        }
        confirmLabel="Восстановить мир"
        tone="danger"
        loading={busy === "restore"}
        onConfirm={() => void handleRestore()}
        onClose={() => {
          if (busy !== "restore") {
            setRestoreTarget(null);
            setRestoreError(null);
          }
        }}
      >
        {restoreError ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {restoreError}
          </div>
        ) : null}
      </ConfirmDialog>

      <ConfirmDialog
        open={Boolean(deleteTarget)}
        title="Удалить бэкап?"
        description={
          deleteTarget ? (
            <>
              Резервная копия мира «
              <span className="font-medium text-frost-text">{deleteTarget.worldName}</span>» от{" "}
              {formatDate(deleteTarget.createdAt)} будет удалена без возможности восстановления.
            </>
          ) : undefined
        }
        confirmLabel="Удалить бэкап"
        tone="danger"
        loading={busy === "delete"}
        onConfirm={() => void handleDelete()}
        onClose={() => {
          if (busy !== "delete") {
            setDeleteTarget(null);
            setDeleteError(null);
          }
        }}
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
