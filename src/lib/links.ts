import { open } from "@tauri-apps/plugin-shell";

/** Домены, которые разрешено открывать во внешнем браузере. */
const ALLOWED_EXTERNAL_HOSTS = new Set([
  "login.microsoftonline.com",
  "www.microsoft.com",
  "microsoft.com",
  "ely.by",
  "account.ely.by",
  "modrinth.com",
  "www.modrinth.com",
  "curseforge.com",
  "www.curseforge.com",
  "github.com",
  "adoptium.net",
  "www.adoptium.net",
  "cloudflare.com",
  "www.cloudflare.com",
]);

export const EXTERNAL_LINKS = {
  modrinth: { label: "Modrinth", url: "https://modrinth.com" },
  curseforge: { label: "CurseForge", url: "https://www.curseforge.com/minecraft" },
  adoptium: { label: "Adoptium", url: "https://adoptium.net" },
  elyby: { label: "Ely.by", url: "https://ely.by" },
} as const;

export function isAllowedExternalUrl(raw: string): boolean {
  try {
    const url = new URL(raw);
    return url.protocol === "https:" && ALLOWED_EXTERNAL_HOSTS.has(url.hostname.toLowerCase());
  } catch {
    return false;
  }
}

/** Открывает внешнюю https-ссылку только из белого списка. */
export async function openExternal(raw: string): Promise<void> {
  if (!isAllowedExternalUrl(raw)) {
    throw new Error("Ссылка не входит в список разрешённых.");
  }
  await open(raw);
}

export function isAbsolutePath(path: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\") || path.startsWith("/");
}

/** Открывает папку, путь к которой вернул backend. */
export async function openFolder(path: string): Promise<void> {
  if (!path || !isAbsolutePath(path)) {
    throw new Error("Некорректный путь к папке.");
  }
  await open(path);
}
