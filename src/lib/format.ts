import type {
  AccountType,
  BackupTrigger,
  JvmPreset,
  LoaderKind,
  MemoryMode,
  SourceKind,
} from "./types";

export function cn(...parts: Array<string | false | null | undefined>): string {
  return parts.filter(Boolean).join(" ");
}

export function loaderLabel(kind: LoaderKind): string {
  switch (kind) {
    case "vanilla":
      return "Vanilla";
    case "fabric":
      return "Fabric";
    case "quilt":
      return "Quilt";
    case "forge":
      return "Forge";
    case "neoforge":
      return "NeoForge";
  }
}

export function sourceLabel(kind: SourceKind): string {
  switch (kind) {
    case "created":
      return "Создана в Frostborn";
    case "imported":
      return "Импортирована";
    case "modpack":
      return "Модпак";
    case "p2p":
      return "P2P-синхронизация";
  }
}

export function crashCategoryLabel(category: string): string {
  switch (category) {
    case "OUT_OF_MEMORY":
      return "Нехватка памяти";
    case "JAVA_INCOMPATIBLE":
      return "Неподходящая Java";
    case "MOD_CONFLICT":
      return "Конфликт модов";
    case "MOD_DEPENDENCY":
      return "Не хватает зависимости";
    case "UNKNOWN":
      return "Причина не определена";
    default:
      return category;
  }
}

export function backupTriggerLabel(trigger: BackupTrigger): string {
  switch (trigger) {
    case "manual":
      return "Ручной";
    case "before_launch":
      return "Перед запуском";
    case "before_sync":
      return "Перед синхронизацией";
    case "before_restore":
      return "Перед восстановлением";
  }
}

export function accountTypeLabel(type: AccountType): string {
  switch (type) {
    case "microsoft":
      return "Microsoft";
    case "elyby":
      return "Ely.by";
    case "offline":
      return "Оффлайн";
  }
}

export function jvmPresetLabel(preset: JvmPreset): string {
  switch (preset) {
    case "standard":
      return "Стандартные";
    case "g1gc":
      return "G1GC";
    case "zgc":
      return "ZGC (Java 21)";
  }
}

export function memoryModeLabel(mode: MemoryMode): string {
  return mode === "auto" ? "Авто" : "Вручную";
}

export function formatPlaytime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) return "Ещё не запускалась";
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 1) return "Меньше минуты";
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours === 0) return `${minutes} мин`;
  if (minutes === 0) return `${hours} ч`;
  return `${hours} ч ${minutes} мин`;
}

const dateFormatter = new Intl.DateTimeFormat("ru-RU", {
  day: "2-digit",
  month: "short",
  year: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

export function formatDate(iso: string | null | undefined): string {
  if (!iso) return "—";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "—";
  return dateFormatter.format(date).replace(" г.", "");
}

export function osLabel(os: string): string {
  switch (os.toLowerCase()) {
    case "windows":
      return "Windows";
    case "macos":
      return "macOS";
    case "linux":
      return "Linux";
    default:
      return os;
  }
}

export function archLabel(arch: string): string {
  switch (arch.toLowerCase()) {
    case "x86_64":
      return "x64";
    case "aarch64":
      return "ARM64";
    case "x86":
      return "x86";
    default:
      return arch;
  }
}

export function pluralize(count: number, forms: [string, string, string]): string {
  const mod10 = count % 10;
  const mod100 = count % 100;
  if (mod10 === 1 && mod100 !== 11) return forms[0];
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return forms[1];
  return forms[2];
}

const compactFormatter = new Intl.NumberFormat("ru-RU", {
  notation: "compact",
  maximumFractionDigits: 1,
});

export function formatCompact(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) return "0";
  return compactFormatter.format(value);
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes < 1024) return `${bytes} Б`;
  const units = ["КиБ", "МиБ", "ГиБ", "ТиБ"];
  let value = bytes / 1024;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value >= 100 ? value.toFixed(0) : value.toFixed(1)} ${units[index]}`;
}

export function monogram(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return "?";
  const first = Array.from(trimmed)[0] ?? "?";
  return first.toUpperCase();
}
