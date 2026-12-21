import { useEffect, useState } from "react";

import { cn, monogram } from "../../lib/format";
import { api } from "../../lib/ipc";

const ICON_CACHE_LIMIT = 300;
const iconCache = new Map<string, string>();
const pendingIconLoads = new Map<string, Promise<string | null>>();

function cacheIcon(url: string, dataUrl: string): void {
  // Простой LRU-порядок: Map хранит порядок вставки, переставляем использованный ключ в конец.
  if (iconCache.has(url)) iconCache.delete(url);
  iconCache.set(url, dataUrl);
  if (iconCache.size > ICON_CACHE_LIMIT) {
    const oldest = iconCache.keys().next().value;
    if (oldest !== undefined) iconCache.delete(oldest);
  }
}

function loadIcon(url: string): Promise<string | null> {
  const cached = iconCache.get(url);
  if (cached !== undefined) return Promise.resolve(cached);
  const pending = pendingIconLoads.get(url);
  if (pending) return pending;
  const request = api
    .catalogGetIcon(url)
    .then((value) => {
      pendingIconLoads.delete(url);
      // Ошибки/пустые ответы не кэшируем навсегда: при следующем показе иконка запросится снова.
      if (value) {
        cacheIcon(url, value);
        return value;
      }
      return null;
    })
    .catch(() => {
      pendingIconLoads.delete(url);
      return null;
    });
  pendingIconLoads.set(url, request);
  return request;
}

export function CatalogIcon({
  iconUrl,
  title,
  size = "md",
}: {
  iconUrl: string | null;
  title: string;
  size?: "sm" | "md";
}) {
  const [dataUrl, setDataUrl] = useState<string | null>(() => {
    if (!iconUrl) return null;
    return iconCache.get(iconUrl) ?? null;
  });

  useEffect(() => {
    let active = true;
    if (!iconUrl) {
      setDataUrl(null);
      return;
    }
    const cached = iconCache.get(iconUrl);
    if (cached !== undefined) {
      setDataUrl(cached);
      return;
    }
    setDataUrl(null);
    void loadIcon(iconUrl).then((value) => {
      if (active) setDataUrl(value);
    });
    return () => {
      active = false;
    };
  }, [iconUrl]);

  return (
    <div
      className={cn(
        "flex shrink-0 items-center justify-center overflow-hidden border border-slate-800/80 bg-frost-bg/50 font-semibold text-sky-300",
        size === "sm" ? "h-10 w-10 rounded-lg text-sm" : "h-12 w-12 rounded-xl text-base",
      )}
      aria-hidden="true"
    >
      {dataUrl ? (
        <img src={dataUrl} alt="" className="h-full w-full object-cover" />
      ) : (
        monogram(title)
      )}
    </div>
  );
}
