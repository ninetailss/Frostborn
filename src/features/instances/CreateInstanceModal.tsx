import { useEffect, useMemo, useState, type FormEvent, type KeyboardEvent } from "react";
import {
  Box,
  Check,
  Layers,
  Loader2,
  Plus,
  RefreshCw,
} from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Field, Input, Select } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useResource } from "../../hooks/useResource";
import { cn } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import type { InstanceDetail, LoaderKind } from "../../lib/types";

const LOADER_OPTIONS: Array<{ kind: LoaderKind; label: string; description: string }> = [
  {
    kind: "vanilla",
    label: "Vanilla",
    description: "Чистая версия Minecraft без модовых загрузчиков",
  },
  {
    kind: "fabric",
    label: "Fabric",
    description: "Лёгкий загрузчик модов и оптимизаций",
  },
  {
    kind: "quilt",
    label: "Quilt",
    description: "Современный загрузчик на основе Fabric",
  },
  {
    kind: "forge",
    label: "Forge",
    description: "Классический загрузчик крупных модпаков",
  },
  {
    kind: "neoforge",
    label: "NeoForge",
    description: "Форк Forge для новых версий Minecraft",
  },
];

function loaderLabel(kind: LoaderKind): string {
  return LOADER_OPTIONS.find((item) => item.kind === kind)?.label ?? "Vanilla";
}

export interface CreateInstanceModalProps {
  open: boolean;
  onClose: () => void;
  onCreated: (instance: InstanceDetail) => void;
}

export function CreateInstanceModal({ open, onClose, onCreated }: CreateInstanceModalProps) {
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const [name, setName] = useState("");
  const [version, setVersion] = useState("");
  const [loaderKind, setLoaderKind] = useState<LoaderKind>("vanilla");
  const [loaderVersion, setLoaderVersion] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [installTaskId, setInstallTaskId] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const versionsResource = useResource(() => api.listMinecraftVersions(), []);
  const loaderResource = useResource(
    () =>
      loaderKind === "vanilla"
        ? Promise.resolve({ versions: [] })
        : api.listLoaderVersions(loaderKind, version.trim()),
    [loaderKind, version],
  );

  const versionOptions = useMemo(() => {
    const all = versionsResource.data?.versions ?? [];
    const releases = all.filter((item) => item.versionType === "release");
    return releases.length > 0 ? releases : all;
  }, [versionsResource.data]);

  const loaderOptions = useMemo(() => {
    if (loaderKind === "vanilla") return [];
    const all = loaderResource.data?.versions ?? [];
    if (loaderKind === "fabric" || loaderKind === "quilt") {
      const stable = all.filter((item) => item.stable);
      if (stable.length > 0) return stable;
    }
    return all;
  }, [loaderKind, loaderResource.data]);

  useEffect(() => {
    if (open) {
      setName("");
      setVersion("");
      setLoaderKind("vanilla");
      setLoaderVersion("");
      setError(null);
      setSubmitting(false);
      setInstallTaskId(null);
      setCancelling(false);
    }
  }, [open]);

  useEffect(() => {
    if (!open || version) return;
    const first = versionOptions[0];
    if (first) setVersion(first.id);
  }, [open, version, versionOptions]);

  useEffect(() => {
    if (loaderKind === "vanilla") return;
    if (loaderOptions.length === 0) {
      setLoaderVersion("");
      return;
    }
    if (!loaderOptions.some((item) => item.version === loaderVersion)) {
      setLoaderVersion(loaderOptions[0].version);
    }
  }, [loaderKind, loaderOptions, loaderVersion]);

  const installProgress = installTaskId ? tasks[installTaskId] : undefined;

  const selectLoader = (kind: LoaderKind) => {
    setLoaderKind(kind);
    setLoaderVersion("");
    if (error) setError(null);
  };

  const handleLoaderKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (submitting) return;
    if (!["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"].includes(event.key)) return;
    event.preventDefault();
    const currentIndex = Math.max(
      0,
      LOADER_OPTIONS.findIndex((item) => item.kind === loaderKind),
    );
    const delta = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
    const next = LOADER_OPTIONS[(currentIndex + delta + LOADER_OPTIONS.length) % LOADER_OPTIONS.length];
    selectLoader(next.kind);
    const container = event.currentTarget;
    window.requestAnimationFrame(() => {
      container.querySelector<HTMLButtonElement>(`[data-value="${next.kind}"]`)?.focus();
    });
  };

  const handleClose = () => {
    if (!submitting) onClose();
  };

  const cancelInstall = async () => {
    if (!installTaskId || cancelling) return;
    setCancelling(true);
    try {
      await api.cancelTask(installTaskId);
    } catch {
      setCancelling(false);
    }
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (submitting) return;
    const trimmedName = name.trim();
    const trimmedVersion = version.trim();
    const trimmedLoader = loaderVersion.trim();

    if (!trimmedName) {
      setError("Введите название сборки.");
      return;
    }
    if (Array.from(trimmedName).length > 48) {
      setError("Название сборки должно быть не длиннее 48 символов.");
      return;
    }
    if (!trimmedVersion) {
      setError("Укажите версию Minecraft, например 1.21.1.");
      return;
    }
    if (loaderKind !== "vanilla" && !trimmedLoader) {
      setError(`Выберите версию загрузчика ${loaderLabel(loaderKind)}.`);
      return;
    }

    const taskId = loaderKind === "vanilla" ? null : crypto.randomUUID();
    setSubmitting(true);
    setError(null);
    setInstallTaskId(taskId);
    setCancelling(false);
    try {
      const created = await api.createInstance({
        name: trimmedName,
        minecraftVersion: trimmedVersion,
        loaderKind,
        loaderVersion: loaderKind === "vanilla" ? null : trimmedLoader,
        taskId,
      });
      push({
        tone: "success",
        title: "Сборка создана",
        description:
          loaderKind === "vanilla"
            ? `«${created.name}» на Minecraft ${created.minecraftVersion} готова к запуску.`
            : `«${created.name}» на Minecraft ${created.minecraftVersion} с ${loaderLabel(loaderKind)} ${trimmedLoader}.`,
      });
      onCreated(created);
    } catch (reason) {
      const appError = toAppError(reason);
      if (appError.code === "TASK_CANCELLED") {
        setError("Установка загрузчика отменена. Сборка не создана.");
      } else {
        setError(appError.details ? `${appError.message} (${appError.details})` : appError.message);
      }
    } finally {
      setSubmitting(false);
      setInstallTaskId(null);
      setCancelling(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={handleClose}
      title="Новая сборка"
      description="Название, версия Minecraft и загрузчик."
      size="md"
      closeOnOverlay={!submitting}
      hideCloseButton={submitting}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={submitting}>
            Отмена
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="create-instance-form"
            icon={Plus}
            loading={submitting}
            disabled={
              submitting ||
              Boolean(versionsResource.loading && !versionsResource.data) ||
              (loaderKind !== "vanilla" &&
                (loaderResource.loading || loaderOptions.length === 0))
            }
          >
            Создать сборку
          </Button>
        </>
      }
    >
      <form id="create-instance-form" onSubmit={handleSubmit} className="space-y-4" noValidate>
        <Field
          label="Название сборки"
          htmlFor="create-instance-name"
          hint="До 48 символов."
        >
          <Input
            id="create-instance-name"
            name="name"
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              if (error) setError(null);
            }}
            placeholder="Например, Frostborn 1.21.1"
            maxLength={48}
            autoFocus
            autoComplete="off"
            disabled={submitting}
            invalid={Boolean(error) && !name.trim()}
          />
        </Field>

        <Field
          label="Версия Minecraft"
          htmlFor="create-instance-version"
          hint={
            versionsResource.data
              ? versionsResource.data.source === "cache"
                ? "Сеть недоступна — показаны сохранённые версии."
                : "Выберите версию Minecraft."
              : versionsResource.error
                ? "Не удалось загрузить список — введите версию вручную или повторите."
                : "Загружаем список версий…"
          }
        >
          {versionsResource.loading && !versionsResource.data ? (
            <div className="flex h-10 items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/60 px-3 text-xs text-frost-muted">
              <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
              Загрузка списка версий…
            </div>
          ) : versionsResource.error && !versionsResource.data ? (
            <div className="space-y-2">
              <Input
                id="create-instance-version"
                name="minecraft-version"
                value={version}
                onChange={(event) => {
                  setVersion(event.target.value);
                  if (error) setError(null);
                }}
                placeholder="Например, 1.21.1"
                maxLength={32}
                spellCheck={false}
                autoComplete="off"
                disabled={submitting}
                className="font-mono"
                invalid={Boolean(error) && Boolean(version.trim())}
              />
              <div className="flex flex-wrap items-center gap-2 text-xs text-frost-danger">
                <span className="min-w-0 flex-1">
                  {versionsResource.error.message}
                </span>
                <Button
                  variant="ghost"
                  size="sm"
                  icon={RefreshCw}
                  onClick={versionsResource.reload}
                  disabled={versionsResource.loading}
                >
                  Повторить
                </Button>
              </div>
            </div>
          ) : (
            <Select
              id="create-instance-version"
              name="minecraft-version"
              value={version}
              onChange={(event) => {
                setVersion(event.target.value);
                if (error) setError(null);
              }}
              disabled={submitting}
              invalid={Boolean(error) && !version}
            >
              {versionOptions.length === 0 ? <option value="">Нет доступных версий</option> : null}
              {versionOptions.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.id}
                </option>
              ))}
            </Select>
          )}
        </Field>

        <div>
          <div className="mb-2 text-sm font-medium leading-5 text-frost-muted">Загрузчик</div>
          <div
            role="radiogroup"
            aria-label="Загрузчик"
            onKeyDown={handleLoaderKeyDown}
            className="space-y-2"
          >
            <button
              type="button"
              role="radio"
              data-value="vanilla"
              aria-checked={loaderKind === "vanilla"}
              tabIndex={loaderKind === "vanilla" ? 0 : -1}
              disabled={submitting}
              onClick={() => selectLoader("vanilla")}
              className={cn(
                "flex w-full items-center gap-3 rounded-xl border px-4 py-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-60",
                loaderKind === "vanilla"
                  ? "border-sky-400/40 bg-sky-400/[0.07]"
                  : "border-slate-800/80 bg-frost-bg/35 hover:border-sky-400/30",
              )}
            >
              <span
                className={cn(
                  "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border",
                  loaderKind === "vanilla"
                    ? "border-sky-400/20 bg-frost-bg/50 text-sky-300"
                    : "border-slate-800/80 bg-frost-bg/40 text-frost-muted",
                )}
              >
                <Box className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
              </span>
              <span className="min-w-0 flex-1">
                <span className="block text-sm font-medium text-frost-text">Vanilla</span>
                <span className="block text-xs leading-relaxed text-frost-muted">
                  {LOADER_OPTIONS[0].description}
                </span>
              </span>
              {loaderKind === "vanilla" ? (
                <Check className="h-4 w-4 shrink-0 text-sky-300" strokeWidth={2} aria-hidden="true" />
              ) : null}
            </button>

            <div className="grid grid-cols-2 gap-2">
              {LOADER_OPTIONS.filter((item) => item.kind !== "vanilla").map((item) => {
                const active = loaderKind === item.kind;
                return (
                  <button
                    key={item.kind}
                    type="button"
                    role="radio"
                    data-value={item.kind}
                    aria-checked={active}
                    tabIndex={active ? 0 : -1}
                    disabled={submitting}
                    title={item.description}
                    onClick={() => selectLoader(item.kind)}
                    className={cn(
                      "flex items-center justify-between gap-2 rounded-xl border px-4 py-3 text-left transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-60",
                      active
                        ? "border-sky-400/40 bg-sky-400/[0.07] text-frost-text"
                        : "border-slate-800/80 bg-frost-bg/35 text-frost-muted hover:border-sky-400/30 hover:text-frost-text",
                    )}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <Layers
                        className={cn("h-4 w-4 shrink-0", active ? "text-sky-300" : "text-frost-muted")}
                        strokeWidth={1.9}
                        aria-hidden="true"
                      />
                      <span className="truncate text-sm font-medium">{item.label}</span>
                    </span>
                    {active ? (
                      <Check className="h-4 w-4 shrink-0 text-sky-300" strokeWidth={2} aria-hidden="true" />
                    ) : null}
                  </button>
                );
              })}
            </div>
          </div>
          <p className="mt-2 text-xs leading-relaxed text-frost-muted">
            {loaderKind === "vanilla"
              ? "Vanilla не требует установки загрузчика."
              : "Загрузчик установится сразу после создания сборки."}
          </p>
        </div>

        {loaderKind !== "vanilla" ? (
          <Field
            label={`Версия ${loaderLabel(loaderKind)}`}
            htmlFor="create-instance-loader-version"
            hint={
              loaderResource.data
                ? `Доступно версий: ${loaderOptions.length}.`
                : loaderResource.error
                  ? "Не удалось загрузить список версий."
                  : "Загружаем версии…"
            }
          >
            {loaderResource.loading ? (
              <div className="flex h-10 items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/60 px-3 text-xs text-frost-muted">
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                Загрузка версий {loaderLabel(loaderKind)}…
              </div>
            ) : loaderResource.error ? (
              <div className="flex flex-wrap items-center gap-2 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-3 py-3 text-xs text-frost-danger">
                <span className="min-w-0 flex-1">{loaderResource.error.message}</span>
                <Button
                  variant="ghost"
                  size="sm"
                  icon={RefreshCw}
                  onClick={loaderResource.reload}
                  disabled={loaderResource.loading}
                >
                  Повторить
                </Button>
              </div>
            ) : loaderOptions.length === 0 ? (
              <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                Для Minecraft {version || "—"} версий {loaderLabel(loaderKind)} нет.
                Выберите другой загрузчик или версию игры.
              </div>
            ) : (
              <Select
                id="create-instance-loader-version"
                name="loader-version"
                value={loaderVersion}
                onChange={(event) => {
                  setLoaderVersion(event.target.value);
                  if (error) setError(null);
                }}
                disabled={submitting}
                invalid={Boolean(error) && !loaderVersion}
                className="font-mono"
              >
                {loaderOptions.map((item) => (
                  <option key={item.version} value={item.version}>
                    {item.version}
                    {item.stable ? " · стабильная" : ""}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        ) : null}

        {installProgress && submitting ? (
          <TaskProgressView
            task={installProgress}
            onCancel={cancelInstall}
            cancelling={cancelling}
          />
        ) : null}

        {error ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {error}
          </div>
        ) : null}

        <p className="text-xs leading-relaxed text-frost-muted">
          Сборка получит отдельную папку и настройки запуска. Java и файлы игры подготовятся при
          первом запуске.
        </p>
      </form>
    </Modal>
  );
}
