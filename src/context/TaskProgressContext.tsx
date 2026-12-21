import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";

import { onTaskProgress } from "../lib/events";
import type { TaskProgress } from "../lib/types";

interface TaskProgressContextValue {
  tasks: Record<string, TaskProgress>;
  latest: TaskProgress | null;
  dismiss: (taskId: string) => void;
}

const TaskProgressContext = createContext<TaskProgressContextValue | null>(null);

const FINAL_STAGES = new Set(["done", "error", "cancelled"]);
const FINISHED_RETENTION_MS = 5000;

/** Хранит последние события `task-progress` по taskId для всех экранов. */
export function TaskProgressProvider({ children }: { children: ReactNode }) {
  const [tasks, setTasks] = useState<Record<string, TaskProgress>>({});
  const [latest, setLatest] = useState<TaskProgress | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    const cleanupTimers = new Set<number>();

    onTaskProgress((progress) => {
      if (disposed) return;
      setTasks((previous) => ({ ...previous, [progress.taskId]: progress }));
      setLatest(progress);
      if (FINAL_STAGES.has(progress.stage)) {
        // Даём UI прочитать финальный статус и убираем запись, чтобы карта не росла всю сессию.
        const finishedId = progress.taskId;
        const timer = window.setTimeout(() => {
          cleanupTimers.delete(timer);
          setTasks((previous) => {
            if (!(finishedId in previous)) return previous;
            const next = { ...previous };
            delete next[finishedId];
            return next;
          });
        }, FINISHED_RETENTION_MS);
        cleanupTimers.add(timer);
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
      unlisten?.();
      for (const timer of cleanupTimers) window.clearTimeout(timer);
    };
  }, []);

  const dismiss = useCallback((taskId: string) => {
    setTasks((previous) => {
      if (!(taskId in previous)) return previous;
      const next = { ...previous };
      delete next[taskId];
      return next;
    });
  }, []);

  const value = useMemo(() => ({ tasks, latest, dismiss }), [tasks, latest, dismiss]);
  return <TaskProgressContext.Provider value={value}>{children}</TaskProgressContext.Provider>;
}

export function useTaskProgress(): TaskProgressContextValue {
  const context = useContext(TaskProgressContext);
  if (!context) throw new Error("useTaskProgress должен использоваться внутри TaskProgressProvider");
  return context;
}

export function isTaskActive(task: TaskProgress | undefined | null): boolean {
  return Boolean(task && !FINAL_STAGES.has(task.stage));
}
