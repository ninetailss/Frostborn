import { useEffect, useState } from "react";

import { cn, monogram } from "../../lib/format";
import { api } from "../../lib/ipc";

const iconCache = new Map<string, string | null>();
const pendingIconLoads = new Map<string, Promise<string | null>>();

function loadIcon(url: string): Promise<string | null> {
  const cached = iconCache.get(url);
  if (cached !== undefined) return Promise.resolve(cached);
  const pending = pendingIconLoads.get(url);
  if (pending) return pending;
  const request = api
    .catalogGetIcon(url)
    .then((value) => {
      iconCache.set(url, value);
      pendingIconLoads.delete(url);
      return value;
    })
    .catch(() => {
      iconCache.set(url, null);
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
        size === "sm" ? "h-10 w-10 rounded-xl text-sm" : "h-12 w-12 rounded-2xl text-base",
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
