import { useCallback } from "react";

import { useToast } from "../components/ui/Toast";
import { errorMessage } from "../lib/ipc";
import { openExternal, openFolder } from "../lib/links";

/** Безопасное открытие папок и внешних ссылок с уведомлением об ошибке. */
export function useShellActions() {
  const { push } = useToast();

  const openFolderSafe = useCallback(
    async (path: string, label = "папку") => {
      try {
        await openFolder(path);
      } catch (error) {
        push({
          tone: "error",
          title: `Не удалось открыть ${label}`,
          description: errorMessage(error),
        });
      }
    },
    [push],
  );

  const openLinkSafe = useCallback(
    async (url: string) => {
      try {
        await openExternal(url);
      } catch (error) {
        push({
          tone: "error",
          title: "Не удалось открыть ссылку",
          description: errorMessage(error),
        });
      }
    },
    [push],
  );

  return { openFolderSafe, openLinkSafe };
}
