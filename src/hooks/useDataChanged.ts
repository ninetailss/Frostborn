import { useEffect, useRef } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";

import { onDataChanged } from "../lib/events";
import type { DataChangedEvent } from "../lib/types";

/**
 * Подписка на `data-changed` backend с фильтром по сущностям.
 * `entities` может содержать "*" для всех событий.
 */
export function useDataChanged(
  entities: string[],
  handler: (event: DataChangedEvent) => void,
): void {
  const handlerRef = useRef(handler);
  handlerRef.current = handler;
  const key = entities.join("|");

  useEffect(() => {
    const wanted = new Set(key.split("|"));
    let disposed = false;
    let unlisten: UnlistenFn | undefined;

    onDataChanged((event) => {
      if (wanted.has("*") || wanted.has(event.entity)) {
        handlerRef.current(event);
      }
    })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Если окно запущено вне Tauri (например, в обычном браузере), событий не будет.
      });

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [key]);
}
