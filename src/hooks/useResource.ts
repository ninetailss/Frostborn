import { useCallback, useEffect, useRef, useState } from "react";

import { toAppError } from "../lib/ipc";
import type { AppError } from "../lib/types";

export interface ResourceState<T> {
  data: T | null;
  loading: boolean;
  error: AppError | null;
  reload: () => void;
  setData: (data: T) => void;
}

interface ResourceSnapshot<T> {
  key: string;
  data: T | null;
  loading: boolean;
  error: AppError | null;
}

function depsKey(deps: readonly unknown[]): string {
  try {
    return JSON.stringify(deps);
  } catch {
    return deps.map(String).join("|");
  }
}

/**
 * Загружает асинхронные данные с состояниями loading/error/data.
 * - При `reload()` того же ключа сохраняет предыдущие данные до ответа.
 * - При смене ключа (вкладка, поиск, фильтр, сборка) старые данные не показываются:
 *   до ответа или при ошибке возвращается `null`, чтобы UI не выдавал устаревший результат за новый.
 */
export function useResource<T>(loader: () => Promise<T>, deps: readonly unknown[]): ResourceState<T> {
  const key = depsKey(deps);
  const [snapshot, setSnapshot] = useState<ResourceSnapshot<T>>({
    key,
    data: null,
    loading: true,
    error: null,
  });
  const [tick, setTick] = useState(0);
  const loaderRef = useRef(loader);
  loaderRef.current = loader;

  useEffect(() => {
    let active = true;
    setSnapshot((previous) =>
      previous.key === key
        ? { ...previous, loading: true, error: null }
        : { key, data: null, loading: true, error: null },
    );
    loaderRef
      .current()
      .then((result) => {
        if (!active) return;
        setSnapshot({ key, data: result, loading: false, error: null });
      })
      .catch((reason: unknown) => {
        if (!active) return;
        setSnapshot((previous) => ({
          key,
          data: previous.key === key ? previous.data : null,
          loading: false,
          error: toAppError(reason),
        }));
      });
    return () => {
      active = false;
    };
  }, [key, tick]);

  const reload = useCallback(() => setTick((value) => value + 1), []);
  const setData = useCallback((next: T) => {
    setSnapshot((previous) => ({ key: previous.key, data: next, loading: false, error: null }));
  }, []);

  const current: ResourceSnapshot<T> =
    snapshot.key === key ? snapshot : { key, data: null, loading: true, error: null };
  return { data: current.data, loading: current.loading, error: current.error, reload, setData };
}
