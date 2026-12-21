import { memo, useDeferredValue, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import type { UnlistenFn } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  ArrowDown,
  Copy,
  Download,
  Eraser,
  MemoryStick,
  Package,
  RefreshCw,
  Search,
  Terminal,
} from "lucide-react";

import { Button } from "../../../components/ui/Button";
import { Card, CardHeader } from "../../../components/ui/Card";
import { Badge, EmptyState, StatusPill } from "../../../components/ui/Feedback";
import { Input } from "../../../components/ui/Form";
import { TaskProgressView } from "../../../components/ui/TaskProgressView";
import { useToast } from "../../../components/ui/Toast";
import { useTaskProgress } from "../../../context/TaskProgressContext";
import { useResource } from "../../../hooks/useResource";
import { onGameLog, onGameState } from "../../../lib/events";
import { cn, crashCategoryLabel, formatDate } from "../../../lib/format";
import { api, toAppError } from "../../../lib/ipc";
import type {
  CrashAnalysis,
  InstanceDetail,
  LogLine,
  SessionSummary,
} from "../../../lib/types";

type LevelFilter = "all" | "INFO" | "WARN" | "ERROR";

const LEVELS: Array<{ value: LevelFilter; label: string }> = [
  { value: "all", label: "Все" },
  { value: "INFO", label: "INFO" },
  { value: "WARN", label: "WARN" },
  { value: "ERROR", label: "ERROR" },
];

/** Ограничение буфера в памяти и числа строк, одновременно живущих в DOM. */
const MAX_BUFFER_LINES = 10_000;
const MAX_RENDERED_LINES = 500;

function mergeLines(previous: LogLine[], incoming: LogLine[]): LogLine[] {
  if (incoming.length === 0) return previous;
  const last = previous[previous.length - 1];
  if (!last || incoming[0].seq > last.seq) {
    const next = previous.concat(incoming);
    return next.length > MAX_BUFFER_LINES ? next.slice(next.length - MAX_BUFFER_LINES) : next;
  }
  const map = new Map<number, LogLine>();
  for (const line of previous) map.set(line.seq, line);
  for (const line of incoming) map.set(line.seq, line);
  const merged = Array.from(map.values()).sort((a, b) => a.seq - b.seq);
  return merged.length > MAX_BUFFER_LINES ? merged.slice(merged.length - MAX_BUFFER_LINES) : merged;
}

function levelTextClass(level: string): string {
  switch (level) {
    case "INFO":
      return "text-frost-text";
    case "WARN":
      return "text-frost-warning";
    case "ERROR":
      return "text-frost-danger";
    default:
      return "text-frost-muted";
  }
}

const LogRow = memo(function LogRow({ line }: { line: LogLine }) {
  return (
    <div className="flex gap-2 whitespace-pre-wrap break-words">
      <span className="w-10 shrink-0 select-none text-right text-xs leading-5 tabular-nums text-frost-muted">
        {line.seq}
      </span>
      <span
        className={cn(
          "w-12 shrink-0 select-none text-xs font-semibold leading-5",
          levelTextClass(line.level),
        )}
      >
        {line.level === "OTHER" ? "LOG" : line.level}
      </span>
      <span className={cn("min-w-0 flex-1", levelTextClass(line.level))}>{line.line}</span>
    </div>
  );
});

function requiredJavaFromCrash(analysis: CrashAnalysis): number | null {
  if (analysis.requiredJavaMajor !== null && analysis.requiredJavaMajor !== undefined) {
    return analysis.requiredJavaMajor;
  }
  const match = analysis.summary.match(/Java (\d+)/);
  return match ? Number(match[1]) : null;
}

type FixMode = "java" | "memory" | "restart";

export function ConsoleTab({ instance }: { instance: InstanceDetail }) {
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const navigate = useNavigate();
  const resource = useResource(() => api.getConsoleHistory(instance.id), [instance.id]);
  const [lines, setLines] = useState<LogLine[]>([]);
  const [session, setSession] = useState<SessionSummary | null>(null);
  const [level, setLevel] = useState<LevelFilter>("all");
  const [query, setQuery] = useState("");
  const deferredQuery = useDeferredValue(query);
  const [autoScroll, setAutoScroll] = useState(true);
  const logRef = useRef<HTMLDivElement>(null);
  const [fixMode, setFixMode] = useState<FixMode | null>(null);
  const [fixTaskId, setFixTaskId] = useState<string | null>(null);
  const fixProgress = fixTaskId ? tasks[fixTaskId] : undefined;

  useEffect(() => {
    if (!resource.data) return;
    const historyLines = resource.data.lines;
    // История не должна затирать live-строки, пришедшие по событию до/во время reload:
    // история перезаписывает совпавшие seq, а более свежие live-строки сохраняются.
    setLines((previous) => mergeLines(previous, historyLines));
    setSession(resource.data.session);
  }, [resource.data]);

  useEffect(() => {
    setLines([]);
    setSession(null);
    setFixMode(null);
    setFixTaskId(null);
  }, [instance.id]);

  useEffect(() => {
    let disposed = false;
    let unlistenLog: UnlistenFn | undefined;
    let unlistenState: UnlistenFn | undefined;

    onGameLog((event) => {
      if (disposed || event.instanceId !== instance.id) return;
      setLines((previous) => mergeLines(previous, event.lines));
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenLog = fn;
      })
      .catch(() => undefined);

    onGameState((event) => {
      if (disposed || event.instanceId !== instance.id) return;
      if (event.state === "starting" || event.state === "running") {
        setLines([]);
        setSession((previous) => ({
          sessionId: event.sessionId,
          running: true,
          ready: event.state === "running",
          startedAt: previous?.sessionId === event.sessionId ? previous.startedAt : "",
          exitCode: null,
          stoppedByUser: false,
          finishedAt: null,
          crashAnalysis: null,
        }));
        resource.reload();
        return;
      }
      setSession((previous) => ({
        sessionId: event.sessionId,
        running: false,
        ready: false,
        startedAt: previous?.sessionId === event.sessionId ? previous.startedAt : "",
        exitCode: event.exitCode ?? null,
        stoppedByUser: Boolean(event.stoppedByUser),
        finishedAt: previous?.finishedAt ?? null,
        crashAnalysis: event.crashAnalysis ?? previous?.crashAnalysis ?? null,
      }));
      resource.reload();
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenState = fn;
      })
      .catch(() => undefined);

    return () => {
      disposed = true;
      unlistenLog?.();
      unlistenState?.();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instance.id]);

  const filtered = useMemo(() => {
    const normalized = deferredQuery.trim().toLowerCase();
    return lines.filter((line) => {
      if (level !== "all" && line.level !== level) return false;
      if (normalized && !line.line.toLowerCase().includes(normalized)) return false;
      return true;
    });
  }, [lines, level, deferredQuery]);

  const visibleLines = useMemo(
    () =>
      filtered.length > MAX_RENDERED_LINES
        ? filtered.slice(filtered.length - MAX_RENDERED_LINES)
        : filtered,
    [filtered],
  );

  // Зависим от seq последней строки, а не только от длины: после лимита в 500 строк длина
  // перестаёт расти, но новые строки продолжают поступать.
  const lastVisibleSeq = visibleLines.length > 0 ? visibleLines[visibleLines.length - 1].seq : 0;
  useEffect(() => {
    if (autoScroll && logRef.current) {
      logRef.current.scrollTop = logRef.current.scrollHeight;
    }
  }, [lastVisibleSeq, autoScroll]);

  const copyLines = async () => {
    if (filtered.length === 0) return;
    try {
      await navigator.clipboard.writeText(filtered.map((line) => line.line).join("\n"));
      push({ tone: "success", title: "Лог скопирован", description: `Строк: ${filtered.length}.` });
    } catch {
      push({
        tone: "error",
        title: "Не удалось скопировать лог",
        description: "Буфер обмена недоступен в этой среде.",
      });
    }
  };

  const clearLines = () => {
    setLines([]);
  };

  const isRunning = Boolean(session?.running) || instance.running;
  const isReady = session?.running ? session.ready : instance.gameReady;
  const crash: CrashAnalysis | null = session?.crashAnalysis ?? null;

  const handleRestart = async () => {
    if (fixMode) return;
    setFixMode("restart");
    try {
      await api.launchInstance(instance.id);
      push({
        tone: "success",
        title: "Запускаем игру",
        description: "Ход запуска и логи появятся здесь.",
      });
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось запустить игру",
        description: toAppError(reason).message,
      });
    } finally {
      setFixMode(null);
    }
  };

  const handleFixJavaAndRestart = async (major: number) => {
    if (fixMode) return;
    const taskId = crypto.randomUUID();
    setFixMode("java");
    setFixTaskId(taskId);
    try {
      await api.installJavaRuntime(major, taskId);
      await api.updateInstance(instance.id, {
        java: { mode: "auto", major: null, executable: null },
      });
      await api.launchInstance(instance.id);
      push({
        tone: "success",
        title: `Java ${major} установлена`,
        description: "Запускаем игру с подходящей Java.",
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Загрузка Java отменена" });
      } else {
        push({
          tone: "error",
          title: "Не удалось установить Java",
          description: error.message,
        });
      }
    } finally {
      setFixMode(null);
      setFixTaskId(null);
    }
  };

  const handleIncreaseMemoryAndRestart = async () => {
    if (fixMode) return;
    setFixMode("memory");
    try {
      await api.updateInstance(instance.id, {
        memory: { mode: "auto", minMb: 512, maxMb: 4096 },
      });
      await api.launchInstance(instance.id);
      push({
        tone: "success",
        title: "Память увеличена",
        description: "Запускаем игру с автоматическим объёмом памяти.",
      });
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось перезапустить игру",
        description: toAppError(reason).message,
      });
    } finally {
      setFixMode(null);
    }
  };

  const statusPill =
    isRunning && !isReady ? (
      <StatusPill tone="accent" pulse>
        Запуск игры…
      </StatusPill>
    ) : isRunning ? (
      <StatusPill tone="success" pulse>
        Игра запущена
      </StatusPill>
    ) : crash ? (
      <StatusPill tone="danger">Игра закрылась с ошибкой</StatusPill>
    ) : session?.stoppedByUser ? (
      <StatusPill tone="neutral">Остановлено пользователем</StatusPill>
    ) : session && session.exitCode !== null && session.exitCode !== undefined ? (
      session.exitCode === 0 ? (
        <StatusPill tone="success">Игра закрыта</StatusPill>
      ) : (
        <StatusPill tone="danger">Игра закрылась с ошибкой</StatusPill>
      )
    ) : (
      <StatusPill tone="neutral">Игра не запущена</StatusPill>
    );

  const requiredJava = crash ? requiredJavaFromCrash(crash) : null;
  const isModCrash = crash
    ? ["MOD_CONFLICT", "MOD_DEPENDENCY"].includes(crash.category)
    : false;

  const crashActions = crash ? (
    <div className="flex flex-wrap items-center gap-2">
      {crash.category === "JAVA_INCOMPATIBLE" && requiredJava !== null ? (
        <Button
          variant="primary"
          icon={Download}
          loading={fixMode === "java"}
          disabled={fixMode !== null || isRunning}
          onClick={() => void handleFixJavaAndRestart(requiredJava)}
        >
          Скачать Java {requiredJava} и перезапустить
        </Button>
      ) : crash.category === "OUT_OF_MEMORY" ? (
        <Button
          variant="primary"
          icon={MemoryStick}
          loading={fixMode === "memory"}
          disabled={fixMode !== null || isRunning}
          onClick={() => void handleIncreaseMemoryAndRestart()}
        >
          Увеличить память и перезапустить
        </Button>
      ) : (
        <Button
          variant="primary"
          icon={RefreshCw}
          loading={fixMode === "restart"}
          disabled={fixMode !== null || isRunning}
          onClick={() => void handleRestart()}
        >
          Перезапустить игру
        </Button>
      )}
      {isModCrash ? (
        <Button
          variant="secondary"
          icon={Package}
          disabled={fixMode !== null}
          onClick={() => navigate(`/instances/${instance.id}?tab=mods`)}
        >
          Открыть вкладку «Моды»
        </Button>
      ) : null}
    </div>
  ) : null;

  const truncated = filtered.length > visibleLines.length;

  return (
    <div className="space-y-5">
      {crash ? (
        <CrashAnalysisCard
          analysis={crash}
          actions={crashActions}
        >
          {fixProgress && fixMode === "java" ? (
            <TaskProgressView
              task={fixProgress}
              className="mt-4"
              onCancel={() => fixTaskId && void api.cancelTask(fixTaskId).catch(() => undefined)}
            />
          ) : null}
        </CrashAnalysisCard>
      ) : null}

      <Card className="p-5">
        <CardHeader
          icon={Terminal}
          title="Консоль"
          description="Вывод игры в реальном времени."
          action={statusPill}
        />

        <div className="mt-5 flex flex-wrap items-center gap-2">
          <div
            role="group"
            aria-label="Фильтр по уровню логов"
            className="inline-flex rounded-xl border border-slate-800/80 bg-frost-bg/50 p-1"
          >
            {LEVELS.map((item) => {
              const active = level === item.value;
              return (
                <button
                  key={item.value}
                  type="button"
                  aria-pressed={active}
                  onClick={() => setLevel(item.value)}
                  className={cn(
                    "rounded-lg border px-3 py-1.5 font-mono text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70",
                    active
                      ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
                      : "border-transparent text-frost-muted hover:text-frost-text",
                  )}
                >
                  {item.label}
                </button>
              );
            })}
          </div>

          <div className="relative min-w-[220px] flex-1 sm:max-w-sm">
            <Search
              className="pointer-events-none absolute left-3 top-1/2 z-10 h-4 w-4 -translate-y-1/2 text-frost-muted"
              strokeWidth={1.9}
              aria-hidden="true"
            />
            <Input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Поиск по строкам лога…"
              className="h-9 pl-9 text-xs"
              aria-label="Поиск по строкам лога"
              name="console-search"
              autoComplete="off"
              spellCheck={false}
            />
          </div>

          <div className="ml-auto flex flex-wrap items-center gap-2">
            <button
              type="button"
              aria-pressed={autoScroll}
              onClick={() => setAutoScroll((value) => !value)}
              title="Автоматически прокручивать консоль к новым строкам"
              className={cn(
                "inline-flex h-8 items-center gap-1.5 rounded-lg border px-3 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70",
                autoScroll
                  ? "border-sky-400/20 bg-sky-400/10 text-sky-300"
                  : "border-slate-800/80 bg-frost-bg/40 text-frost-muted hover:text-frost-text",
              )}
            >
              <ArrowDown className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
              Автопрокрутка
            </button>
            <Button
              variant="secondary"
              size="sm"
              icon={Copy}
              disabled={filtered.length === 0}
              onClick={copyLines}
            >
              Копировать
            </Button>
            <Button
              variant="ghost"
              size="sm"
              icon={Eraser}
              disabled={lines.length === 0}
              onClick={clearLines}
            >
              Очистить
            </Button>
          </div>
        </div>

        {filtered.length === 0 ? (
          <div className="mt-4 flex h-[420px] items-center justify-center overflow-hidden rounded-xl border border-slate-800/80 bg-frost-bg/80">
            <EmptyState
              icon={Terminal}
              title={lines.length > 0 ? "Нет строк по выбранному фильтру" : "Логов пока нет"}
              description={
                lines.length > 0
                  ? "Измените уровень фильтра или поисковый запрос."
                  : "Запустите игру — логи появятся здесь. При ошибке выше появится разбор."
              }
              className="border-0 bg-transparent"
            />
          </div>
        ) : (
          <div
            ref={logRef}
            className="mt-4 h-[420px] overflow-y-auto rounded-xl border border-slate-800/80 bg-frost-bg/80 p-4 font-mono text-xs leading-relaxed"
            role="log"
            aria-live="off"
            aria-label="Лог игры"
          >
            {truncated ? (
              <div className="mb-2 rounded-lg border border-slate-800/70 bg-frost-bg/50 px-3 py-1.5 font-sans text-xs text-frost-muted">
                Показаны последние {visibleLines.length} строк из {filtered.length}.
              </div>
            ) : null}
            {visibleLines.map((line) => (
              <LogRow key={line.seq} line={line} />
            ))}
          </div>
        )}

        <div className="mt-3 flex flex-wrap items-center justify-between gap-2 text-xs text-frost-muted">
          <span>Строк: {lines.length}</span>
          <span>
            {filtered.length > 0
              ? `Показано: ${visibleLines.length} из ${filtered.length}`
              : isRunning && !isReady
                ? "Игра запускается — ожидание вывода"
                : isRunning
                  ? "Игра запущена — ожидание вывода"
                  : "Ожидание запуска игры"}
          </span>
        </div>
      </Card>
    </div>
  );
}

export function CrashAnalysisCard({
  analysis,
  actions,
  children,
}: {
  analysis: CrashAnalysis;
  actions?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <Card className="border-frost-danger/25 p-5" role="region" aria-label="Разбор ошибки запуска">
      <CardHeader
        icon={AlertTriangle}
        iconClassName="border-frost-danger/25 bg-frost-danger/10 text-frost-danger"
        title={analysis.title}
        description={analysis.summary}
        action={
          <div className="flex flex-wrap items-center gap-2">
            <Badge tone="danger">{crashCategoryLabel(analysis.category)}</Badge>
            {analysis.exitCode !== null ? (
              <Badge tone="neutral">Код выхода: {analysis.exitCode}</Badge>
            ) : null}
          </div>
        }
      />

      {actions ? <div className="mt-4">{actions}</div> : null}
      {children}

      <div className="mt-5 grid gap-5 lg:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
        <div className="space-y-4">
          {analysis.culpritMods.length > 0 ? (
            <div>
              <h3 className="text-xs font-medium text-frost-muted">
                Подозреваемые моды
              </h3>
              <ul className="mt-2 space-y-2">
                {analysis.culpritMods.map((mod) => (
                  <li
                    key={`${mod.name}-${mod.fileName ?? ""}`}
                    className="rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3"
                  >
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-sm font-medium text-frost-text">{mod.name}</span>
                      {mod.fileName ? (
                        <span className="font-mono text-xs text-frost-muted">{mod.fileName}</span>
                      ) : null}
                    </div>
                    <p className="mt-0.5 text-xs leading-relaxed text-frost-muted">{mod.reason}</p>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}

          <div>
            <h3 className="text-xs font-medium text-frost-muted">
              Что сделать
            </h3>
            <ul className="mt-2 list-inside list-disc space-y-2 text-sm leading-relaxed text-frost-text">
              {analysis.recommendations.map((item, index) => (
                <li key={index}>{item}</li>
              ))}
            </ul>
          </div>
        </div>

        <details className="group self-start rounded-xl border border-slate-800/80 bg-frost-bg/30 px-4 py-3">
          <summary className="cursor-pointer select-none rounded-md text-xs font-medium text-frost-muted transition-colors hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70">
            Подробнее для поддержки
          </summary>
          <div className="mt-3 space-y-2">
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-frost-muted">
              {analysis.reportPath ? (
                <span className="break-all" title={analysis.reportPath}>
                  crash-report: <span className="font-mono">{analysis.reportPath}</span>
                </span>
              ) : null}
              {analysis.logPath ? (
                <span className="break-all" title={analysis.logPath}>
                  log: <span className="font-mono">{analysis.logPath}</span>
                </span>
              ) : null}
              <span>Проанализировано: {formatDate(analysis.analyzedAt)}</span>
            </div>
            <pre className="max-h-64 overflow-auto whitespace-pre-wrap break-words rounded-lg border border-slate-800/80 bg-frost-bg/60 p-3 font-mono text-xs leading-relaxed text-frost-muted">
              {analysis.evidence.length > 0 ? analysis.evidence.join("\n") : "Нет доступных фрагментов."}
            </pre>
          </div>
        </details>
      </div>
    </Card>
  );
}
