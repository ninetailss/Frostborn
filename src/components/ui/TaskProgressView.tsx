import { XCircle } from "lucide-react";

import { cn, formatBytes } from "../../lib/format";
import type { TaskProgress } from "../../lib/types";
import { Button } from "./Button";
import { ProgressBar } from "./Feedback";

export function taskStageLabel(stage: string): string {
  switch (stage) {
    case "starting":
      return "Подготовка";
    case "resolving":
      return "Получение данных";
    case "preparing":
      return "Подготовка";
    case "preview":
      return "Проверка подключения";
    case "diff":
      return "Сравнение файлов";
    case "checking":
      return "Проверка файлов";
    case "downloading":
    case "syncing":
      return "Загрузка";
    case "verifying":
      return "Проверка";
    case "extracting":
      return "Распаковка";
    case "installing":
      return "Установка";
    case "loader":
      return "Установка загрузчика";
    case "applying":
      return "Применение файлов";
    case "copying":
      return "Копирование файлов";
    case "backup":
    case "backing_up":
      return "Резервное копирование";
    case "restoring":
      return "Восстановление мира";
    case "habits":
      return "Применение привычек";
    case "server":
      return "Запуск сервера";
    case "upnp":
      return "Настройка UPnP";
    case "tunnel":
      return "Запуск туннеля";
    case "online":
      return "Раздача активна";
    case "done":
      return "Готово";
    case "error":
      return "Ошибка";
    case "cancelled":
      return "Отменено";
    default:
      return stage;
  }
}

export interface TaskProgressViewProps {
  task: TaskProgress;
  onCancel?: () => void;
  cancelling?: boolean;
  className?: string;
}

/** Компактная карточка прогресса длительной операции. */
export function TaskProgressView({ task, onCancel, cancelling = false, className }: TaskProgressViewProps) {
  const active = !["done", "error", "cancelled"].includes(task.stage);
  const percent = task.percent;
  // Пока задача активна, не показываем 100% раньше времени (например, 99.6% округлялось в 100%).
  const shownPercent =
    percent === null ? null : active ? Math.min(99, Math.floor(percent)) : Math.round(percent);
  const bytes =
    task.bytesDone !== null && task.bytesTotal !== null
      ? `${formatBytes(task.bytesDone)} из ${formatBytes(task.bytesTotal)}`
      : null;

  return (
    <div className={cn("rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-4", className)}>
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="truncate text-sm font-medium text-frost-text">{task.label}</div>
          <div className="mt-0.5 text-xs text-frost-muted">
            {taskStageLabel(task.stage)}
            {task.message ? ` · ${task.message}` : ""}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {shownPercent !== null ? (
            <span className="font-mono text-xs tabular-nums text-sky-300">{shownPercent}%</span>
          ) : null}
          {onCancel && active ? (
            <Button
              variant="ghost"
              size="sm"
              icon={XCircle}
              loading={cancelling}
              onClick={onCancel}
              title="Отменить задачу"
            >
              Отменить
            </Button>
          ) : null}
        </div>
      </div>
      <ProgressBar
        className="mt-3"
        value={shownPercent ?? 0}
        indeterminate={percent === null && active}
        label={`${task.label}: ${taskStageLabel(task.stage)}`}
      />
      {(bytes || (task.total !== null && task.total > 0)) && active ? (
        <div className="mt-2 flex flex-wrap justify-between gap-2 font-mono text-xs tabular-nums text-frost-muted">
          <span>
            {task.total !== null && task.total > 0
              ? `${Math.min(task.current, task.total)} / ${task.total}`
              : ""}
          </span>
          <span>{bytes ?? ""}</span>
        </div>
      ) : null}
    </div>
  );
}
