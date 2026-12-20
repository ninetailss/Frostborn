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

/** Хранит последние события `task-progress` по taskId для всех экранов. */
export function TaskProgressProvider({ children }: { children: ReactNode }) {
  const [tasks, setTasks] = useState<Record<string, TaskProgress>>({});
  const [latest, setLatest] = useState<TaskProgress | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    onTaskProgress((progress) => {
      if (disposed) return;
      setTasks((previous) => ({ ...previous, [progress.taskId]: progress }));
      setLatest(progress);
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
  }, []);

  const dismiss = useCallback((taskId: string) => {
    setTasks((previous) => {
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
  return Boolean(task && !["done", "error", "cancelled"].includes(task.stage));
}
