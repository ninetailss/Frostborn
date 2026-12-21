import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  ChevronDown,
  Coffee,
  Download,
  Layers,
  Loader2,
  MemoryStick,
  Monitor,
  RadioTower,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  SlidersHorizontal,
  Wrench,
} from "lucide-react";

import { Button } from "../../../components/ui/Button";
import { Card, CardHeader } from "../../../components/ui/Card";
import { StatusPill } from "../../../components/ui/Feedback";
import {
  Field,
  Input,
  SegmentedControl,
  Select,
  Switch,
  Textarea,
} from "../../../components/ui/Form";
import {
  JvmPresetField,
  MemoryField,
  MIN_MEMORY_MB,
} from "../../../components/ui/SettingsControls";
import { TaskProgressView } from "../../../components/ui/TaskProgressView";
import { useToast } from "../../../components/ui/Toast";
import { useResource } from "../../../hooks/useResource";
import { useUnsavedChangesWarning } from "../../../hooks/useUnsavedChangesWarning";
import { useTaskProgress } from "../../../context/TaskProgressContext";
import { cn } from "../../../lib/format";
import { api, toAppError } from "../../../lib/ipc";
import { loaderLabel } from "../../../lib/format";
import type {
  InstanceDetail,
  JavaMode,
  JvmPreset,
  LoaderKind,
  MemorySettings,
} from "../../../lib/types";

const LOADER_CHOICES: Array<{ kind: LoaderKind; label: string }> = [
  { kind: "vanilla", label: "Vanilla" },
  { kind: "fabric", label: "Fabric" },
  { kind: "quilt", label: "Quilt" },
  { kind: "forge", label: "Forge" },
  { kind: "neoforge", label: "NeoForge" },
];

interface LaunchFormState {
  memory: MemorySettings;
  preset: JvmPreset;
  extraArgsText: string;
  windowWidth: string;
  windowHeight: string;
  fullscreen: boolean;
  quickJoinServer: string;
  quickJoinPort: string;
  javaMode: JavaMode;
  javaExecutable: string;
}

function formFromInstance(instance: InstanceDetail): LaunchFormState {
  const dto = instance;
  return {
    memory: {
      mode: dto.memory.mode,
      minMb: Math.max(dto.memory.minMb, MIN_MEMORY_MB),
      maxMb: Math.max(dto.memory.maxMb, MIN_MEMORY_MB),
    },
    preset: dto.jvm.preset,
    extraArgsText: dto.jvm.extraArgs.join("\n"),
    windowWidth: String(dto.window.width),
    windowHeight: String(dto.window.height),
    fullscreen: dto.window.fullscreen,
    quickJoinServer: dto.quickJoin.server ?? "",
    quickJoinPort: String(dto.quickJoin.port),
    javaMode: dto.java.mode,
    javaExecutable: dto.java.executable ?? "",
  };
}

function parseIntStrict(raw: string): number | null {
  const value = raw.trim();
  if (!/^\d+$/.test(value)) return null;
  const parsed = Number(value);
  return Number.isSafeInteger(parsed) ? parsed : null;
}

export interface LaunchSettingsTabProps {
  instance: InstanceDetail;
  onUpdated: (updated: InstanceDetail) => void;
  onDirtyChange?: (dirty: boolean) => void;
}

export function LaunchSettingsTab({ instance, onUpdated, onDirtyChange }: LaunchSettingsTabProps) {
  const { push } = useToast();
  const baseline = useMemo(() => formFromInstance(instance), [instance]);
  const [form, setForm] = useState<LaunchFormState>(() => formFromInstance(instance));
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const javaResource = useResource(() => api.detectJavaRuntimes(), []);
  const requirementResource = useResource(
    () => api.getJavaRequirement(instance.minecraftVersion),
    [instance.minecraftVersion],
  );
  const { tasks } = useTaskProgress();
  const [javaTaskId, setJavaTaskId] = useState<string | null>(null);
  const [javaBusy, setJavaBusy] = useState<"download" | "ensure" | null>(null);
  const [javaDetecting, setJavaDetecting] = useState(false);
  const [javaCancelling, setJavaCancelling] = useState(false);
  const javaProgress = javaTaskId ? tasks[javaTaskId] : undefined;
  const requiredJava = requirementResource.data?.requiredMajor ?? null;
  const javaRuntimes = javaResource.data ?? [];
  const refreshJava = async () => {
    try {
      const runtimes = await api.detectJavaRuntimes();
      javaResource.setData(runtimes);
      return runtimes;
    } catch (reason) {
      javaResource.reload();
      throw reason;
    }
  };
  const handleDetectJava = async () => {
    if (javaDetecting) return;
    setJavaDetecting(true);
    try {
      const runtimes = await refreshJava();
      push({
        tone: "success",
        title: "Поиск Java завершён",
        description: `Найдено Java: ${runtimes.length}.`,
      });
    } catch (reason) {
      push({ tone: "error", title: "Не удалось найти Java", description: toAppError(reason).message });
    } finally {
      setJavaDetecting(false);
    }
  };
  const runJavaTask = async (mode: "download" | "ensure") => {
    if (javaBusy || requiredJava === null) return;
    const taskId = crypto.randomUUID();
    setJavaTaskId(taskId);
    setJavaBusy(mode);
    setJavaCancelling(false);
    try {
      const runtime =
        mode === "download"
          ? await api.installJavaRuntime(requiredJava, taskId)
          : await api.ensureJava(instance.id, taskId);
      // Сбой повторного сканирования не должен превращать успешную установку в ошибку.
      await refreshJava().catch(() => undefined);
      push({
        tone: "success",
        title: "Java готова",
        description: `${runtime.vendor} ${runtime.version} · Java ${runtime.major} · ${runtime.arch}`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Операция с Java отменена" });
      } else {
        push({ tone: "error", title: "Не удалось подготовить Java", description: error.message });
      }
    } finally {
      setJavaBusy(null);
      setJavaTaskId(null);
      setJavaCancelling(false);
    }
  };
  const cancelJavaTask = async () => {
    if (!javaTaskId || javaCancelling) return;
    setJavaCancelling(true);
    try {
      await api.cancelTask(javaTaskId);
    } catch {
      setJavaCancelling(false);
    }
  };

  const [loaderKindChoice, setLoaderKindChoice] = useState<LoaderKind>(instance.loader.kind);
  const [loaderVersionChoice, setLoaderVersionChoice] = useState(instance.loader.version ?? "");
  const [loaderError, setLoaderError] = useState<string | null>(null);
  const [loaderBusy, setLoaderBusy] = useState(false);
  const [loaderTaskId, setLoaderTaskId] = useState<string | null>(null);
  const [loaderCancelling, setLoaderCancelling] = useState(false);
  const loaderProgress = loaderTaskId ? tasks[loaderTaskId] : undefined;
  const loaderVersionsResource = useResource(
    () =>
      loaderKindChoice === "vanilla"
        ? Promise.resolve({ versions: [] })
        : api.listLoaderVersions(loaderKindChoice, instance.minecraftVersion),
    [loaderKindChoice, instance.minecraftVersion],
  );
  const loaderVersionOptions = useMemo(() => {
    if (loaderKindChoice === "vanilla") return [];
    const all = loaderVersionsResource.data?.versions ?? [];
    if (loaderKindChoice === "fabric" || loaderKindChoice === "quilt") {
      const stable = all.filter((item) => item.stable);
      if (stable.length > 0) return stable;
    }
    return all;
  }, [loaderKindChoice, loaderVersionsResource.data]);

  useEffect(() => {
    setLoaderKindChoice(instance.loader.kind);
    setLoaderVersionChoice(instance.loader.version ?? "");
    setLoaderError(null);
  }, [instance.id]);

  useEffect(() => {
    if (loaderKindChoice === "vanilla") return;
    if (loaderVersionOptions.length === 0) {
      setLoaderVersionChoice("");
      return;
    }
    if (!loaderVersionOptions.some((item) => item.version === loaderVersionChoice)) {
      const preferred =
        loaderVersionOptions.find((item) => item.version === instance.loader.version) ??
        loaderVersionOptions[0];
      setLoaderVersionChoice(preferred.version);
    }
  }, [loaderKindChoice, loaderVersionOptions, loaderVersionChoice, instance.loader.version]);

  const loaderUnchanged =
    loaderKindChoice === instance.loader.kind &&
    (loaderKindChoice === "vanilla" ||
      (loaderVersionChoice === (instance.loader.version ?? "") &&
        Boolean(instance.loader.resolvedVersionId)));

  const handleInstallLoader = async () => {
    if (loaderBusy || loaderKindChoice === "vanilla") return;
    if (!loaderVersionChoice.trim()) {
      setLoaderError("Выберите версию загрузчика.");
      return;
    }
    const taskId = crypto.randomUUID();
    setLoaderBusy(true);
    setLoaderError(null);
    setLoaderTaskId(taskId);
    setLoaderCancelling(false);
    try {
      const updated = await api.installLoader(
        instance.id,
        loaderKindChoice,
        loaderVersionChoice,
        taskId,
      );
      onUpdated(updated);
      push({
        tone: "success",
        title: "Загрузчик установлен",
        description: `${loaderLabel(updated.loader.kind)} ${updated.loader.version ?? ""} · Minecraft ${updated.minecraftVersion}.`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Установка загрузчика отменена" });
      } else {
        const message = error.details ? `${error.message} (${error.details})` : error.message;
        setLoaderError(message);
        push({ tone: "error", title: "Не удалось установить загрузчик", description: error.message });
      }
    } finally {
      setLoaderBusy(false);
      setLoaderTaskId(null);
      setLoaderCancelling(false);
    }
  };

  const cancelLoaderTask = async () => {
    if (!loaderTaskId || loaderCancelling) return;
    setLoaderCancelling(true);
    try {
      await api.cancelTask(loaderTaskId);
    } catch {
      setLoaderCancelling(false);
    }
  };

  const dirty = useMemo(() => JSON.stringify(form) !== JSON.stringify(baseline), [form, baseline]);
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  useUnsavedChangesWarning(dirty);

  useEffect(() => {
    onDirtyChange?.(dirty);
  }, [dirty, onDirtyChange]);

  // Смена сборки — форма всегда пересобирается из новых данных.
  useEffect(() => {
    setForm(formFromInstance(instance));
    setSaveError(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instance.id]);

  // Внешнее обновление данных (data-changed, выход из игры) не затирает несохранённые правки.
  useEffect(() => {
    if (dirtyRef.current) return;
    setForm(formFromInstance(instance));
    setSaveError(null);
  }, [instance]);

  const patchForm = (updater: (previous: LaunchFormState) => LaunchFormState) => {
    setForm(updater);
    if (saveError) setSaveError(null);
  };

  const handleReset = () => {
    setForm(baseline);
    setSaveError(null);
  };

  const handleSubmit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (saving || !dirty) return;

    const width = parseIntStrict(form.windowWidth);
    const height = parseIntStrict(form.windowHeight);
    const port = parseIntStrict(form.quickJoinPort);

    if (width === null || height === null) {
      setSaveError("Ширина и высота окна должны быть целыми числами.");
      return;
    }
    if (width < 320 || width > 7680) {
      setSaveError("Ширина окна должна быть от 320 до 7680 пикселей.");
      return;
    }
    if (height < 240 || height > 4320) {
      setSaveError("Высота окна должна быть от 240 до 4320 пикселей.");
      return;
    }
    if (port === null || port < 1 || port > 65535) {
      setSaveError("Порт Quick Join должен быть целым числом от 1 до 65535.");
      return;
    }
    if (form.javaMode === "manual" && !form.javaExecutable.trim()) {
      setSaveError("Укажите путь к исполняемому файлу Java для ручного режима.");
      return;
    }

    const extraArgs = form.extraArgsText
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0);
    const server = form.quickJoinServer.trim();

    setSaving(true);
    setSaveError(null);
    try {
      const updated = await api.updateInstance(instance.id, {
        memory: {
          mode: form.memory.mode,
          minMb: Math.max(form.memory.minMb, MIN_MEMORY_MB),
          maxMb: Math.max(form.memory.maxMb, MIN_MEMORY_MB),
        },
        jvm: {
          preset: form.preset,
          extraArgs,
        },
        window: {
          width,
          height,
          fullscreen: form.fullscreen,
        },
        quickJoin: {
          server: server.length > 0 ? server : null,
          port,
        },
        java:
          form.javaMode === "auto"
            ? { mode: "auto", major: null, executable: null }
            : {
                mode: "manual",
                major: instance.java.major ?? null,
                executable: form.javaExecutable.trim(),
              },
      });
      onUpdated(updated);
      // Синхронизируем форму с нормализованным ответом backend (trim аргументов и т.п.).
      setForm(formFromInstance(updated));
      setSaveError(null);
      push({
        tone: "success",
        title: "Настройки запуска сохранены",
        description: "Параметры сохранены и применятся при следующем запуске.",
      });
    } catch (reason) {
      const error = toAppError(reason);
      const message = error.details ? `${error.message} (${error.details})` : error.message;
      setSaveError(message);
      push({ tone: "error", title: "Не удалось сохранить настройки", description: error.message });
    } finally {
      setSaving(false);
    }
  };

  const manualRuntime = javaRuntimes.find((runtime) => runtime.executable === form.javaExecutable) ?? null;
  const javaFits = form.javaMode === "auto" || (manualRuntime !== null && (requiredJava === null || manualRuntime.major === requiredJava));

  const handleCheckAndFix = async () => {
    if (javaBusy || saving) return;
    if (form.javaMode === "manual") {
      if (manualRuntime && (requiredJava === null || manualRuntime.major === requiredJava)) {
        push({
          tone: "success",
          title: `Java ${manualRuntime.major} подходит`,
          description: `${manualRuntime.vendor} ${manualRuntime.version}.`,
        });
        return;
      }
      patchForm((previous) => ({ ...previous, javaMode: "auto", javaExecutable: "" }));
      push({
        tone: "info",
        title: "Включили режим «Авто»",
        description: "Frostborn сам подберёт и скачает подходящую Java. Сохраните настройки.",
      });
      return;
    }
    if (requiredJava === null) return;
    const taskId = crypto.randomUUID();
    setJavaTaskId(taskId);
    setJavaBusy("ensure");
    setJavaCancelling(false);
    try {
      if (instance.java.mode !== "auto") {
        const updated = await api.updateInstance(instance.id, {
          java: { mode: "auto", major: null, executable: null },
        });
        onUpdated(updated);
      }
      const runtime = await api.ensureJava(instance.id, taskId);
      await refreshJava().catch(() => undefined);
      push({
        tone: "success",
        title: `Java ${runtime.major} готова`,
        description: `${runtime.vendor} ${runtime.version} · ${runtime.arch}. Можно играть.`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Операция с Java отменена" });
      } else {
        push({ tone: "error", title: "Не удалось подготовить Java", description: error.message });
      }
    } finally {
      setJavaBusy(null);
      setJavaTaskId(null);
      setJavaCancelling(false);
    }
  };

  return (
    <form onSubmit={handleSubmit} className="space-y-5" noValidate>
      <div className="grid gap-5 xl:grid-cols-2">
        <Card className="p-5">
          <CardHeader
            icon={MemoryStick}
            title="Память"
            description="Сколько оперативной памяти выделить игре."
          />
          <div className="mt-5">
            <MemoryField
              value={form.memory}
              onChange={(memory) => patchForm((previous) => ({ ...previous, memory }))}
              disabled={saving}
              autoHint="Frostborn сам выделит память с запасом для системы — обычно 4 ГБ. Если игра тормозит или много модов, выберите 6–8 ГБ вручную."
              manualHint="При запуске значение ограничивается доступной памятью компьютера."
            />
          </div>
        </Card>

        <Card className="p-5">
          <CardHeader
            icon={Coffee}
            title="Java"
            description="Среда выполнения игры. Нужную версию Frostborn подберёт сам."
            action={
              <StatusPill tone={javaFits ? "success" : "warning"}>
                {form.javaMode === "auto"
                  ? "Авто · подходит"
                  : javaFits
                    ? `Java ${manualRuntime?.major ?? ""} · подходит`
                    : "Не подходит"}
              </StatusPill>
            }
          />
          <div className="mt-5 space-y-3">
            <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-sm leading-relaxed text-frost-text">
              {form.javaMode === "auto" ? (
                <>
                  <span className="font-medium">Java: Авто (подходит).</span>{" "}
                  <span className="text-xs text-frost-muted">
                    Frostborn найдёт подходящую Java или скачает её при первом запуске. Для Minecraft{" "}
                    {instance.minecraftVersion}
                    {requiredJava !== null ? ` нужна Java ${requiredJava}` : " версия Java подбирается автоматически"}
                    .
                  </span>
                </>
              ) : (
                <>
                  <span className="font-medium">Java: Вручную.</span>{" "}
                  <span className="break-all font-mono text-xs text-frost-muted">
                    {form.javaExecutable.trim() || "путь не указан"}
                  </span>
                  <div className="mt-1 text-xs text-frost-muted">
                    {javaFits
                      ? `Версия подходит${requiredJava !== null ? ` (нужна Java ${requiredJava})` : ""}.`
                      : `Не подходит${requiredJava !== null ? `: для Minecraft ${instance.minecraftVersion} нужна Java ${requiredJava}` : ""}. Нажмите «Проверить и исправить», чтобы включить «Авто».`}
                  </div>
                </>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="sm"
                icon={Wrench}
                loading={javaBusy === "ensure"}
                disabled={javaBusy !== null || saving || requiredJava === null}
                onClick={() => void handleCheckAndFix()}
                title="Проверить Java и при необходимости скачать подходящую"
              >
                Проверить и исправить
              </Button>
              <span className="text-xs text-frost-muted">
                Ручной выбор Java, Temurin и JVM-аргументы — в разделе «Для продвинутых».
              </span>
            </div>

            {javaProgress && javaBusy === "ensure" ? (
              <TaskProgressView
                task={javaProgress}
                onCancel={cancelJavaTask}
                cancelling={javaCancelling}
              />
            ) : null}
          </div>
        </Card>
      </div>

      <Card className="p-5">
        <CardHeader
          icon={Monitor}
          title="Окно игры"
          description="Размер окна и полноэкранный режим при запуске."
        />
        <div className="mt-5 space-y-4">
          <div className="grid gap-4 sm:grid-cols-2">
            <Field label="Ширина окна, px" htmlFor="launch-window-width">
              <Input
                id="launch-window-width"
                name="window-width"
                type="number"
                min={320}
                max={7680}
                step={1}
                value={form.windowWidth}
                onChange={(event) =>
                  patchForm((previous) => ({ ...previous, windowWidth: event.target.value }))
                }
                disabled={saving}
              />
            </Field>
            <Field label="Высота окна, px" htmlFor="launch-window-height">
              <Input
                id="launch-window-height"
                name="window-height"
                type="number"
                min={240}
                max={4320}
                step={1}
                value={form.windowHeight}
                onChange={(event) =>
                  patchForm((previous) => ({ ...previous, windowHeight: event.target.value }))
                }
                disabled={saving}
              />
            </Field>
          </div>
          <div className="border-t border-slate-800/60 pt-1">
            <Switch
              checked={form.fullscreen}
              onChange={(fullscreen) => patchForm((previous) => ({ ...previous, fullscreen }))}
              label="Полноэкранный режим"
              description="Запускать игру на весь экран."
              disabled={saving}
            />
          </div>
        </div>
      </Card>

      <details className="group rounded-2xl border border-slate-800/80 bg-frost-card/70 backdrop-blur-xl">
        <summary className="flex cursor-pointer list-none items-center justify-between gap-3 rounded-2xl px-5 py-4 transition-colors hover:bg-white/[0.02] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 [&::-webkit-details-marker]:hidden">
          <span className="flex min-w-0 items-center gap-3">
            <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-frost-muted">
              <SlidersHorizontal className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
            </span>
            <span className="min-w-0">
              <span className="block text-base font-semibold leading-6 tracking-tight text-frost-text">
                Для продвинутых
              </span>
              <span className="mt-0.5 block text-sm leading-relaxed text-frost-muted">
                Загрузчик, JVM-аргументы, ручная Java и Quick Join
              </span>
            </span>
          </span>
          <ChevronDown
            className="h-4 w-4 shrink-0 text-frost-muted transition-transform duration-150 group-open:rotate-180"
            strokeWidth={1.9}
            aria-hidden="true"
          />
        </summary>

        <div className="space-y-5 border-t border-slate-800/60 p-5">
          <Card className="p-5">
            <CardHeader
              icon={Layers}
              title="Загрузчик"
              description="Модовый загрузчик для этой сборки."
              action={
                <StatusPill tone={instance.loader.resolvedVersionId ? "success" : "neutral"}>
                  {instance.loader.resolvedVersionId
                    ? `${loaderLabel(instance.loader.kind)} ${instance.loader.version ?? ""} · установлен`
                    : instance.loader.kind === "vanilla"
                      ? "Vanilla"
                      : `${loaderLabel(instance.loader.kind)} · не установлен`}
                </StatusPill>
              }
            />
            <div className="mt-5 space-y-4">
              <div>
                <div className="mb-2 text-sm font-medium leading-5 text-frost-muted">
                  Тип загрузчика
                </div>
                <SegmentedControl
                  value={loaderKindChoice}
                  ariaLabel="Тип загрузчика"
                  disabled={loaderBusy || instance.running}
                  options={LOADER_CHOICES.map((item) => ({ value: item.kind, label: item.label }))}
                  onChange={(next) => {
                    setLoaderKindChoice(next);
                    setLoaderVersionChoice("");
                    setLoaderError(null);
                  }}
                />
              </div>

              {loaderKindChoice !== "vanilla" ? (
                <Field
                  label={`Версия ${loaderLabel(loaderKindChoice)}`}
                  htmlFor="loader-version-select"
                  hint={`Версии для Minecraft ${instance.minecraftVersion}.${
                    loaderVersionsResource.data
                      ? ` Доступно: ${loaderVersionOptions.length}.`
                      : ""
                  }`}
                >
                  {loaderVersionsResource.loading ? (
                    <div className="flex h-10 items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/60 px-3 text-xs text-frost-muted">
                      <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                      Загрузка версий {loaderLabel(loaderKindChoice)}…
                    </div>
                  ) : loaderVersionsResource.error ? (
                    <div className="flex flex-wrap items-center gap-2 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-3 py-3 text-xs text-frost-danger">
                      <span className="min-w-0 flex-1">{loaderVersionsResource.error.message}</span>
                      <Button
                        variant="ghost"
                        size="sm"
                        icon={RefreshCw}
                        onClick={loaderVersionsResource.reload}
                        disabled={loaderVersionsResource.loading}
                      >
                        Повторить
                      </Button>
                    </div>
                  ) : loaderVersionOptions.length === 0 ? (
                    <div className="rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                      Для Minecraft {instance.minecraftVersion} нет доступных версий{" "}
                      {loaderLabel(loaderKindChoice)}.
                    </div>
                  ) : (
                    <Select
                      id="loader-version-select"
                      name="loader-version"
                      value={loaderVersionChoice}
                      onChange={(event) => {
                        setLoaderVersionChoice(event.target.value);
                        setLoaderError(null);
                      }}
                      disabled={loaderBusy || instance.running}
                      className="font-mono"
                    >
                      {loaderVersionOptions.map((item) => (
                        <option key={item.version} value={item.version}>
                          {item.version}
                          {item.stable ? " · стабильная" : ""}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
              ) : (
                <div className="rounded-xl border border-slate-800/70 bg-frost-bg/35 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                  Vanilla — чистая версия Minecraft без модов. Выберите другой загрузчик, чтобы
                  добавить моды.
                </div>
              )}

              {instance.running ? (
                <div className="rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
                  Игра запущена. Остановите её, чтобы изменить загрузчик.
                </div>
              ) : null}

              {loaderProgress && loaderBusy ? (
                <TaskProgressView
                  task={loaderProgress}
                  onCancel={cancelLoaderTask}
                  cancelling={loaderCancelling}
                />
              ) : null}

              {loaderError ? (
                <div
                  role="alert"
                  className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-danger"
                >
                  {loaderError}
                </div>
              ) : null}

              <div className="flex flex-wrap items-center justify-between gap-3">
                <p className="text-xs leading-relaxed text-frost-muted">
                  {loaderKindChoice === "vanilla"
                    ? "Установка не требуется."
                    : loaderKindChoice === "fabric" || loaderKindChoice === "quilt"
                      ? "Загрузчик установится в общий кэш Frostborn."
                      : "Будет запущен официальный установщик загрузчика."}
                </p>
                <Button
                  variant="secondary"
                  icon={Layers}
                  loading={loaderBusy}
                  disabled={
                    loaderBusy ||
                    instance.running ||
                    loaderKindChoice === "vanilla" ||
                    loaderUnchanged ||
                    loaderVersionOptions.length === 0 ||
                    loaderVersionsResource.loading
                  }
                  onClick={handleInstallLoader}
                >
                  {loaderUnchanged ? "Уже установлен" : "Установить загрузчик"}
                </Button>
              </div>
            </div>
          </Card>

          <Card className="p-5">
            <CardHeader
              icon={Coffee}
              title="Java вручную"
              description="Режим выбора, поиск установленных Java и загрузка Temurin."
            />
            <div className="mt-5 space-y-3">
              <SegmentedControl
                value={form.javaMode}
                ariaLabel="Режим выбора Java"
                disabled={saving || javaBusy !== null}
                options={[
                  { value: "auto", label: "Авто" },
                  { value: "manual", label: "Вручную" },
                ]}
                onChange={(javaMode) => patchForm((previous) => ({ ...previous, javaMode }))}
              />

              <div className="rounded-xl border border-slate-800/70 bg-frost-bg/35 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                Java 8 — для Minecraft ≤ 1.16.5, Java 17 — для 1.17–1.20.4, Java 21 — для
                1.20.5–1.21.x, Java 25 — для новых версий 26.x.
                {requiredJava !== null ? (
                  <>
                    {" "}Для Minecraft {instance.minecraftVersion} нужна{" "}
                    <span className="font-medium text-sky-300">Java {requiredJava}</span>.
                  </>
                ) : null}
                {form.javaMode === "auto"
                  ? " Frostborn подберёт подходящую Java или скачает её при запуске."
                  : " Используется указанный путь. Версия Java должна совпадать с требуемой."}
              </div>

              {form.javaMode === "manual" ? (
                <>
                  <Field
                    label="Найденные Java"
                    htmlFor="launch-java-runtime"
                    hint="Java в системе и загруженные Frostborn."
                  >
                    <Select
                      id="launch-java-runtime"
                      name="java-runtime"
                      value={
                        javaRuntimes.some((runtime) => runtime.executable === form.javaExecutable)
                          ? form.javaExecutable
                          : ""
                      }
                      onChange={(event) =>
                        patchForm((previous) => ({
                          ...previous,
                          javaExecutable: event.target.value,
                        }))
                      }
                      disabled={saving || javaBusy !== null}
                    >
                      <option value="">
                        {javaRuntimes.length > 0
                          ? "Выберите установленную Java"
                          : "Java не найдена — скачайте Temurin"}
                      </option>
                      {javaRuntimes.map((runtime) => (
                        <option key={runtime.executable} value={runtime.executable}>
                          Java {runtime.major} · {runtime.version} · {runtime.vendor} ({runtime.arch})
                        </option>
                      ))}
                    </Select>
                  </Field>
                  <Field
                    label="Путь к исполняемому файлу Java"
                    htmlFor="launch-java-executable"
                    hint="Можно выбрать из списка выше или указать путь вручную."
                  >
                    <Input
                      id="launch-java-executable"
                      name="java-executable"
                      value={form.javaExecutable}
                      onChange={(event) =>
                        patchForm((previous) => ({ ...previous, javaExecutable: event.target.value }))
                      }
                      placeholder="C:\Program Files\Eclipse Adoptium\jdk-25\bin\java.exe"
                      className="font-mono text-xs"
                      spellCheck={false}
                      autoComplete="off"
                      disabled={saving}
                    />
                  </Field>
                </>
              ) : null}

              <div className="flex flex-wrap gap-2">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={Search}
                  loading={javaDetecting}
                  disabled={javaBusy !== null || javaDetecting}
                  onClick={handleDetectJava}
                >
                  Найти Java
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  icon={Download}
                  loading={javaBusy === "download"}
                  disabled={javaBusy !== null || requiredJava === null}
                  onClick={() => runJavaTask("download")}
                >
                  {requiredJava !== null ? `Скачать Temurin ${requiredJava}` : "Скачать Temurin"}
                </Button>
                {form.javaMode === "auto" ? (
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={Coffee}
                    loading={javaBusy === "ensure"}
                    disabled={javaBusy !== null || requiredJava === null}
                    onClick={() => runJavaTask("ensure")}
                    title="Подобрать установленную Java или скачать Temurin автоматически"
                  >
                    Подобрать автоматически
                  </Button>
                ) : null}
              </div>

              {javaProgress && javaBusy ? (
                <TaskProgressView
                  task={javaProgress}
                  onCancel={cancelJavaTask}
                  cancelling={javaCancelling}
                />
              ) : null}

              {javaResource.loading && !javaResource.data ? (
                <div className="rounded-xl border border-slate-800/70 bg-frost-bg/35 px-4 py-3 text-xs text-frost-muted">
                  Поиск установленных Java…
                </div>
              ) : javaResource.error && !javaResource.data ? (
                <div className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.05] px-4 py-3 text-xs text-frost-danger">
                  {javaResource.error.message}
                </div>
              ) : javaRuntimes.length === 0 ? (
                <div className="rounded-xl border border-slate-800/70 bg-frost-bg/35 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                  Java не найдена. Нажмите «Найти Java» или скачайте Temurin
                  {requiredJava !== null ? ` ${requiredJava}` : ""} — она появится в списке и будет
                  использована автоматически.
                </div>
              ) : (
                <div className="rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3">
                  <div className="text-xs font-medium text-frost-muted">
                    Найдено Java: {javaRuntimes.length}
                    {requiredJava !== null ? ` · требуется Java ${requiredJava}` : ""}
                  </div>
                  <ul className="mt-2 max-h-36 space-y-2 overflow-y-auto pr-1 text-xs">
                    {javaRuntimes.slice(0, 12).map((runtime) => (
                      <li key={runtime.executable} className="flex items-start justify-between gap-3">
                        <span
                          className="min-w-0 truncate font-mono text-xs text-frost-muted"
                          title={runtime.executable}
                        >
                          {runtime.executable}
                        </span>
                        <span
                          className={cn(
                            "shrink-0 font-medium",
                            runtime.major === requiredJava ? "text-frost-success" : "text-frost-muted",
                          )}
                          title={`${runtime.vendor} ${runtime.version} · ${runtime.arch}`}
                        >
                          Java {runtime.major} ·{" "}
                          {runtime.source === "local"
                            ? "локальная"
                            : runtime.source === "manual"
                              ? "вручную"
                              : "система"}
                        </span>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          </Card>

          <Card className="p-5">
            <CardHeader
              icon={SlidersHorizontal}
              title="JVM-аргументы"
              description="Пресет сборщика мусора и дополнительные аргументы запуска."
            />
            <div className="mt-5 space-y-5">
              <div>
                <div className="mb-2 text-sm font-medium leading-5 text-frost-muted">Пресет JVM</div>
                <JvmPresetField
                  value={form.preset}
                  onChange={(preset) => patchForm((previous) => ({ ...previous, preset }))}
                  disabled={saving}
                />
              </div>
              <Field
                label="Дополнительные JVM-аргументы"
                htmlFor="launch-extra-args"
                hint="Необязательно. По одному аргументу на строку. Пример: -XX:+UseStringDeduplication."
              >
                <Textarea
                  id="launch-extra-args"
                  name="extra-jvm-args"
                  rows={4}
                  value={form.extraArgsText}
                  onChange={(event) =>
                    patchForm((previous) => ({ ...previous, extraArgsText: event.target.value }))
                  }
                  placeholder={"-XX:+UseStringDeduplication\n-Dfile.encoding=UTF-8"}
                  spellCheck={false}
                  autoComplete="off"
                  disabled={saving}
                />
              </Field>
            </div>
          </Card>

          <Card className="p-5">
            <CardHeader
              icon={RadioTower}
              title="Quick Join"
              description="Автоматический вход на сервер при запуске. Оставьте адрес пустым, чтобы отключить."
            />
            <div className="mt-5 space-y-4">
              <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_132px]">
                <Field
                  label="Адрес сервера"
                  htmlFor="launch-quick-join-server"
                  hint="Например, mc.example.org"
                >
                  <Input
                    id="launch-quick-join-server"
                    name="quick-join-server"
                    value={form.quickJoinServer}
                    onChange={(event) =>
                      patchForm((previous) => ({ ...previous, quickJoinServer: event.target.value }))
                    }
                    placeholder="mc.example.org"
                    spellCheck={false}
                    autoComplete="off"
                    disabled={saving}
                  />
                </Field>
                <Field label="Порт" htmlFor="launch-quick-join-port">
                  <Input
                    id="launch-quick-join-port"
                    name="quick-join-port"
                    type="number"
                    min={1}
                    max={65535}
                    step={1}
                    value={form.quickJoinPort}
                    onChange={(event) =>
                      patchForm((previous) => ({ ...previous, quickJoinPort: event.target.value }))
                    }
                    disabled={saving}
                  />
                </Field>
              </div>
            </div>
          </Card>
        </div>
      </details>

      {saveError ? (
        <div
          role="alert"
          className="break-words rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
        >
          {saveError}
        </div>
      ) : null}

      <div className="sticky bottom-0 z-20 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/80 bg-frost-sidebar/90 px-4 py-3 backdrop-blur-xl">
        <div className="flex flex-wrap items-center gap-2">
          <StatusPill tone={dirty ? "warning" : "neutral"}>
            {dirty ? "Есть несохранённые изменения" : "Все изменения сохранены"}
          </StatusPill>
          <span className="text-xs text-frost-muted">Сохраняются в настройках сборки</span>
        </div>
        <div className="flex items-center gap-2">
          <Button
            variant="ghost"
            icon={RotateCcw}
            onClick={handleReset}
            disabled={!dirty || saving}
          >
            Сбросить
          </Button>
          <Button variant="primary" type="submit" icon={Save} loading={saving} disabled={!dirty}>
            Сохранить настройки
          </Button>
        </div>
      </div>
    </form>
  );
}
