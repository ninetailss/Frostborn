import { useState } from "react";
import { Coffee, Download, Search } from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Card, CardHeader } from "../../components/ui/Card";
import { ErrorState, Skeleton } from "../../components/ui/Feedback";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useResource } from "../../hooks/useResource";
import { cn } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";

const MAJORS = [8, 17, 21, 25] as const;

function sourceLabel(source: string): string {
  if (source === "local") return "Локальная";
  if (source === "manual") return "Вручную";
  return "Системная";
}

/** Секция Java в Общих настройках: поиск установленных JDK/JRE и загрузка Temurin 8/17/21/25. */
export function JavaSettingsCard() {
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const resource = useResource(() => api.detectJavaRuntimes(), []);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [busyMajor, setBusyMajor] = useState<number | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const [detecting, setDetecting] = useState(false);

  const progress = taskId ? tasks[taskId] : undefined;
  const busy = busyMajor !== null || detecting;
  const runtimes = resource.data ?? [];

  const detectNow = async () => {
    if (busy) return;
    setDetecting(true);
    try {
      const list = await api.detectJavaRuntimes();
      resource.setData(list);
      push({
        tone: "success",
        title: "Поиск Java завершён",
        description: `Найдено: ${list.length}.`,
      });
    } catch (reason) {
      push({ tone: "error", title: "Не удалось найти Java", description: toAppError(reason).message });
    } finally {
      setDetecting(false);
    }
  };

  const download = async (major: number) => {
    if (busy) return;
    const id = crypto.randomUUID();
    setTaskId(id);
    setBusyMajor(major);
    setCancelling(false);
    try {
      const runtime = await api.installJavaRuntime(major, id);
      // Сбой повторного сканирования не превращает успешную установку в ошибку.
      try {
        const list = await api.detectJavaRuntimes();
        resource.setData(list);
      } catch {
        resource.reload();
      }
      push({
        tone: "success",
        title: `Java ${major} готова`,
        description: `${runtime.vendor} ${runtime.version} · ${runtime.arch}`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Загрузка Java отменена" });
      } else {
        push({ tone: "error", title: "Не удалось установить Java", description: error.message });
      }
    } finally {
      setBusyMajor(null);
      setTaskId(null);
      setCancelling(false);
    }
  };

  const cancel = async () => {
    if (!taskId || cancelling) return;
    setCancelling(true);
    try {
      await api.cancelTask(taskId);
    } catch {
      setCancelling(false);
    }
  };

  return (
    <Card className="p-5">
      <CardHeader
        icon={Coffee}
        title="Java"
        description="Установленные Java и загрузка Temurin 8, 17, 21 или 25."
        action={
          <Button
            variant="secondary"
            size="sm"
            icon={Search}
            loading={detecting}
            disabled={busy}
            onClick={detectNow}
          >
            Найти Java
          </Button>
        }
      />

      <div className="mt-5 space-y-3">
        <div className="flex flex-wrap gap-2">
          {MAJORS.map((major) => (
            <Button
              key={major}
              variant="secondary"
              size="sm"
              icon={Download}
              loading={busyMajor === major}
              disabled={busy}
              onClick={() => download(major)}
              title={`Скачать и установить Temurin ${major}`}
            >
              Скачать Temurin {major}
            </Button>
          ))}
        </div>

        {progress && busyMajor !== null ? (
          <TaskProgressView task={progress} onCancel={cancel} cancelling={cancelling} />
        ) : null}

        {resource.loading && !resource.data ? (
          <div className="space-y-2">
            {Array.from({ length: 3 }).map((_, index) => (
              <Skeleton key={index} className="h-10 w-full rounded-xl" />
            ))}
          </div>
        ) : resource.error && !resource.data ? (
          <ErrorState
            error={resource.error}
            onRetry={resource.reload}
            title="Не удалось найти Java"
            className="px-4 py-3"
          />
        ) : runtimes.length === 0 ? (
          <div className="rounded-xl border border-slate-800/75 bg-frost-bg/35 px-4 py-4 text-xs leading-relaxed text-frost-muted">
            Java не найдена. Скачайте Temurin 8, 17, 21 или 25 — она появится в списке и будет
            использоваться автоматически для подходящих версий Minecraft.
          </div>
        ) : (
          <div className="overflow-hidden rounded-xl border border-slate-800/80">
            <div className="flex items-center justify-between border-b border-slate-800/70 bg-frost-sidebar/50 px-4 py-2 text-xs font-medium text-frost-muted">
              <span>Найденные Java</span>
              <span>{runtimes.length}</span>
            </div>
            <ul className="max-h-64 divide-y divide-slate-800/60 overflow-y-auto">
              {runtimes.map((runtime) => (
                <li key={runtime.executable} className="flex items-start justify-between gap-3 px-4 py-3">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={cn(
                          "inline-flex rounded-md border px-1.5 py-0.5 font-mono text-xs font-medium",
                          runtime.source === "local"
                            ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
                            : "border-slate-700/70 bg-slate-800/40 text-frost-muted",
                        )}
                      >
                        Java {runtime.major}
                      </span>
                      <span className="truncate text-xs text-frost-text">
                        {runtime.vendor} {runtime.version}
                      </span>
                    </div>
                    <div
                      className="mt-1 break-all font-mono text-xs leading-relaxed text-frost-muted"
                      title={runtime.executable}
                    >
                      {runtime.executable}
                    </div>
                  </div>
                  <span className="shrink-0 text-xs text-frost-muted">
                    {runtime.arch} · {sourceLabel(runtime.source)}
                  </span>
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </Card>
  );
}
