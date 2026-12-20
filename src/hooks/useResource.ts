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

/**
 * Загружает асинхронные данные с состояниями loading/error/data.
 * При обновлении уже загруженных данных сохраняет предыдущее значение до ответа.
 */
export function useResource<T>(loader: () => Promise<T>, deps: readonly unknown[]): ResourceState<T> {
  const [data, setDataState] = useState<T | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [tick, setTick] = useState(0);
  const loaderRef = useRef(loader);
  loaderRef.current = loader;

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    loaderRef
      .current()
      .then((result) => {
        if (!active) return;
        setDataState(result);
        setLoading(false);
      })
      .catch((reason: unknown) => {
        if (!active) return;
        setError(toAppError(reason));
        setLoading(false);
      });
    return () => {
      active = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [...deps, tick]);

  const reload = useCallback(() => setTick((value) => value + 1), []);

  const setData = useCallback((next: T) => {
    setDataState(next);
    setError(null);
    setLoading(false);
  }, []);

  return { data, loading, error, reload, setData };
}
