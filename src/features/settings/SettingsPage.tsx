import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Link, useSearchParams } from "react-router-dom";
import {
  Archive,
  Bookmark,
  ChevronDown,
  Code2,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  Info,
  KeyRound,
  RotateCcw,
  Save,
  SlidersHorizontal,
} from "lucide-react";

import { PageHeader } from "../../components/layout/PageHeader";
import { Button } from "../../components/ui/Button";
import { Card, CardHeader } from "../../components/ui/Card";
import { ConfirmDialog } from "../../components/ui/ConfirmDialog";
import { Badge, ErrorState, Skeleton, StatusPill } from "../../components/ui/Feedback";
import { Field, Input, Select, Switch } from "../../components/ui/Form";
import {
  JvmPresetField,
  MemoryField,
  MIN_MEMORY_MB,
} from "../../components/ui/SettingsControls";
import { useToast } from "../../components/ui/Toast";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import { useUnsavedChangesWarning } from "../../hooks/useUnsavedChangesWarning";
import { useShellActions } from "../../hooks/useShellActions";
import { JavaSettingsCard } from "../java/JavaSettingsCard";
import { archLabel, formatBytes, formatDate, osLabel } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import { EXTERNAL_LINKS } from "../../lib/links";
import type {
  AppInfo,
  BackupsConfig,
  ConfigPatch,
  ConfigView,
  HabitsConfig,
  HabitsSnapshot,
  JvmPreset,
  MemorySettings,
} from "../../lib/types";

interface SettingsData {
  config: ConfigView;
  appInfo: AppInfo;
}

interface SettingsForm {
  microsoftClientId: string;
  elybyClientId: string;
  memory: MemorySettings;
  preset: JvmPreset;
  windowWidth: string;
  windowHeight: string;
  fullscreen: boolean;
  habits: HabitsConfig;
  backups: BackupsConfig;
}

function formFromConfig(config: ConfigView): SettingsForm {
  return {
    microsoftClientId: config.microsoftClientId,
    elybyClientId: config.elybyClientId,
    memory: {
      mode: config.defaultMemory.mode,
      minMb: Math.max(config.defaultMemory.minMb, MIN_MEMORY_MB),
      maxMb: Math.max(config.defaultMemory.maxMb, MIN_MEMORY_MB),
    },
    preset: config.defaultJvmPreset,
    windowWidth: String(config.defaultWindow.width),
    windowHeight: String(config.defaultWindow.height),
    fullscreen: config.defaultWindow.fullscreen,
    habits: { ...config.habits },
    backups: { ...config.backups },
  };
}

function parseIntStrict(raw: string): number | null {
  const value = raw.trim();
  if (!/^\d+$/.test(value)) return null;
  const parsed = Number(value);
  return Number.isSafeInteger(parsed) ? parsed : null;
}

function joinPath(base: string, child: string): string {
  const separator = base.includes("\\") ? "\\" : "/";
  return `${base.replace(/[\\/]+$/, "")}${separator}${child}`;
}

export function SettingsPage() {
  const { push } = useToast();
  const { openFolderSafe, openLinkSafe } = useShellActions();
  const [searchParams] = useSearchParams();
  const [devOpen, setDevOpen] = useState(searchParams.get("dev") === "1");
  useEffect(() => {
    if (searchParams.get("dev") === "1") setDevOpen(true);
  }, [searchParams]);

  const resource = useResource<SettingsData>(async () => {
    const [config, appInfo] = await Promise.all([api.getConfig(), api.getAppInfo()]);
    return { config, appInfo };
  }, []);
  useDataChanged(["config"], resource.reload);

  const data = resource.data;
  const baseline = useMemo(() => (data ? formFromConfig(data.config) : null), [data]);

  const habitsResource = useResource<HabitsSnapshot | null>(() => api.getHabits(), []);
  const instancesResource = useResource(() => api.listInstances(), []);
  useDataChanged(["habits"], habitsResource.reload);
  useDataChanged(["instances"], instancesResource.reload);

  const [form, setForm] = useState<SettingsForm | null>(null);
  const [cfKeyInput, setCfKeyInput] = useState("");
  const [showCfKey, setShowCfKey] = useState(false);
  const [clearCfKey, setClearCfKey] = useState(false);
  const [elySecretInput, setElySecretInput] = useState("");
  const [showElySecret, setShowElySecret] = useState(false);
  const [clearElySecret, setClearElySecret] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [habitTargetId, setHabitTargetId] = useState("");
  const [habitApplyBusy, setHabitApplyBusy] = useState(false);
  const [habitClearBusy, setHabitClearBusy] = useState(false);
  const [habitConfirm, setHabitConfirm] = useState<"apply" | "clear" | null>(null);
  const [habitError, setHabitError] = useState<string | null>(null);

  const habitInstances = instancesResource.data?.instances ?? [];
  const habitTarget = habitInstances.find((instance) => instance.id === habitTargetId) ?? null;

  useEffect(() => {
    if (habitTargetId && habitInstances.some((instance) => instance.id === habitTargetId)) return;
    const preferred = habitInstances.find((instance) => !instance.running) ?? habitInstances[0];
    setHabitTargetId(preferred?.id ?? "");
  }, [habitInstances, habitTargetId]);

  const dirty = useMemo(() => {
    if (!form || !baseline) return false;
    return (
      JSON.stringify(form) !== JSON.stringify(baseline) ||
      clearCfKey ||
      cfKeyInput.trim().length > 0 ||
      clearElySecret ||
      elySecretInput.trim().length > 0
    );
  }, [form, baseline, clearCfKey, cfKeyInput, clearElySecret, elySecretInput]);
  const dirtyRef = useRef(dirty);
  dirtyRef.current = dirty;

  useUnsavedChangesWarning(dirty);

  // Внешнее обновление конфигурации (data-changed) не должно молча затирать несохранённые правки.
  useEffect(() => {
    if (!data || dirtyRef.current) return;
    setForm(formFromConfig(data.config));
    setCfKeyInput("");
    setClearCfKey(false);
    setShowCfKey(false);
    setElySecretInput("");
    setClearElySecret(false);
    setShowElySecret(false);
    setSaveError(null);
  }, [data]);

  const patchForm = (updater: (previous: SettingsForm) => SettingsForm) => {
    setForm((previous) => (previous ? updater(previous) : previous));
    if (saveError) setSaveError(null);
  };

  const handleSubmit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (!dirty || saving) return;
    void handleSave();
  };

  const handleReset = () => {
    if (!baseline) return;
    setForm(baseline);
    setCfKeyInput("");
    setClearCfKey(false);
    setShowCfKey(false);
    setElySecretInput("");
    setClearElySecret(false);
    setShowElySecret(false);
    setSaveError(null);
  };

  const handleSave = async () => {
    if (!data || !form || saving) return;
    const width = parseIntStrict(form.windowWidth);
    const height = parseIntStrict(form.windowHeight);
    if (width === null || height === null) {
      setSaveError("Ширина и высота окна по умолчанию должны быть целыми числами.");
      return;
    }
    if (width < 320 || width > 7680) {
      setSaveError("Ширина окна по умолчанию должна быть от 320 до 7680 пикселей.");
      return;
    }
    if (height < 240 || height > 4320) {
      setSaveError("Высота окна по умолчанию должна быть от 240 до 4320 пикселей.");
      return;
    }
    if (!Number.isInteger(form.backups.keepPerWorld) || form.backups.keepPerWorld < 1 || form.backups.keepPerWorld > 100) {
      setSaveError("Хранить бэкапов на один мир: целое число от 1 до 100.");
      return;
    }

    const newKey = cfKeyInput.trim();
    const newElySecret = elySecretInput.trim();
    const patch: ConfigPatch = {
      microsoftClientId: form.microsoftClientId.trim(),
      elybyClientId: form.elybyClientId.trim(),
      defaultMemory: {
        mode: form.memory.mode,
        minMb: Math.max(form.memory.minMb, MIN_MEMORY_MB),
        maxMb: Math.max(form.memory.maxMb, MIN_MEMORY_MB),
      },
      defaultJvmPreset: form.preset,
      defaultWindow: {
        width,
        height,
        fullscreen: form.fullscreen,
      },
      habits: form.habits,
      backups: form.backups,
    };
    if (clearCfKey) {
      patch.curseforgeApiKey = "";
    } else if (newKey.length > 0) {
      patch.curseforgeApiKey = newKey;
    }
    if (clearElySecret) {
      patch.elybyClientSecret = "";
    } else if (newElySecret.length > 0) {
      patch.elybyClientSecret = newElySecret;
    }

    setSaving(true);
    setSaveError(null);
    try {
      const updated = await api.updateConfig(patch);
      setForm(formFromConfig(updated));
      setCfKeyInput("");
      setClearCfKey(false);
      setShowCfKey(false);
      setElySecretInput("");
      setClearElySecret(false);
      setShowElySecret(false);
      resource.setData({ config: updated, appInfo: data.appInfo });
      push({
        tone: "success",
        title: "Настройки сохранены",
        description: clearCfKey
          ? "Ключ CurseForge удалён."
          : newKey.length > 0
            ? "Новый ключ CurseForge сохранён."
            : clearElySecret
              ? "Секрет Ely.by удалён."
              : newElySecret.length > 0
                ? "Секрет Ely.by сохранён."
                : "Изменения сохранены.",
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

  const handleCopyDataDir = async (path: string) => {
    try {
      await navigator.clipboard.writeText(path);
      push({ tone: "success", title: "Путь скопирован", description: path });
    } catch {
      push({
        tone: "error",
        title: "Не удалось скопировать путь",
        description: "Буфер обмена недоступен в этой среде.",
      });
    }
  };

  const requestApplyHabits = () => {
    if (!habitTargetId || !habitTarget) {
      push({ tone: "error", title: "Выберите сборку", description: "Укажите сборку для применения привычек." });
      return;
    }
    if (habitTarget.running) {
      push({
        tone: "error",
        title: "Сборка запущена",
        description: "Остановите игру перед применением «Моих привычек».",
      });
      return;
    }
    setHabitError(null);
    setHabitConfirm("apply");
  };

  const handleApplyHabits = async () => {
    if (!habitTarget || habitApplyBusy) return;
    setHabitApplyBusy(true);
    setHabitError(null);
    try {
      const report = await api.applyHabits(habitTarget.id);
      const parts: string[] = [];
      if (report.optionsTxt) parts.push("настройки игры");
      if (report.serversDat) parts.push("серверы");
      if (report.resourcepacks > 0) parts.push(`ресурспаков: ${report.resourcepacks}`);
      setHabitConfirm(null);
      habitsResource.reload();
      instancesResource.reload();
      push({
        tone: "success",
        title: "«Мои привычки» применены",
        description: parts.length > 0 ? `Сборка «${habitTarget.name}»: ${parts.join(", ")}.` : `Применено к сборке «${habitTarget.name}».`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      const message = error.details ? `${error.message} (${error.details})` : error.message;
      setHabitError(message);
      push({ tone: "error", title: "Не удалось применить привычки", description: error.message });
    } finally {
      setHabitApplyBusy(false);
    }
  };

  const handleClearHabits = async () => {
    if (habitClearBusy) return;
    setHabitClearBusy(true);
    setHabitError(null);
    try {
      await api.clearHabits();
      setHabitConfirm(null);
      habitsResource.reload();
      push({
        tone: "success",
        title: "Сохранённые привычки удалены",
        description: "Настройки игры, серверы и ресурспаки из «Моих привычек» удалены.",
      });
    } catch (reason) {
      const error = toAppError(reason);
      setHabitError(error.message);
      push({ tone: "error", title: "Не удалось удалить привычки", description: error.message });
    } finally {
      setHabitClearBusy(false);
    }
  };

  if (resource.error && !data) {
    return (
      <div>
        <PageHeader title="Общие настройки" description="Параметры Frostborn, которые применяются ко всем сборкам." />
        <ErrorState error={resource.error} onRetry={resource.reload} />
      </div>
    );
  }

  if (!data || !form || !baseline) {
    return (
      <div>
        <PageHeader title="Общие настройки" description="Параметры Frostborn, которые применяются ко всем сборкам." />
        <SettingsSkeleton />
      </div>
    );
  }

  const { config, appInfo } = data;

  return (
    <div>
      <PageHeader
        title="Общие настройки"
        description="Значения запуска по умолчанию, «Мои привычки» и бэкапы миров для всех сборок."
      />

      {resource.error ? (
        <ErrorState
          error={resource.error}
          onRetry={resource.reload}
          title="Не удалось обновить настройки"
          className="mb-5"
        />
      ) : null}

      <form onSubmit={handleSubmit} noValidate>
        <div className="grid items-start gap-5 xl:grid-cols-2">
        <div className="space-y-5">
          <Card className="p-5">
            <CardHeader
              icon={SlidersHorizontal}
              title="Запуск по умолчанию"
              description="Значения для новых сборок. Для существующих — вкладка «Настройки запуска»."
            />
            <div className="mt-5 space-y-5">
              <fieldset>
                <legend className="mb-2 text-sm font-medium leading-5 text-frost-muted">
                  Оперативная память
                </legend>
                <MemoryField
                  value={form.memory}
                  onChange={(memory) => patchForm((previous) => ({ ...previous, memory }))}
                  disabled={saving}
                  autoHint="Для новых сборок память будет подбираться автоматически."
                />
              </fieldset>

              <details className="group rounded-xl border border-slate-800/80 bg-frost-bg/30">
                <summary className="flex cursor-pointer list-none items-center justify-between gap-2 rounded-xl px-4 py-3 text-sm font-medium text-frost-muted transition-colors hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 [&::-webkit-details-marker]:hidden">
                  <span>Для продвинутых: сборщик мусора JVM</span>
                  <ChevronDown
                    className="h-4 w-4 shrink-0 transition-transform duration-150 group-open:rotate-180"
                    strokeWidth={1.9}
                    aria-hidden="true"
                  />
                </summary>
                <div className="border-t border-slate-800/60 p-4">
                  <JvmPresetField
                    value={form.preset}
                    onChange={(preset) => patchForm((previous) => ({ ...previous, preset }))}
                    disabled={saving}
                  />
                </div>
              </details>

              <fieldset>
                <legend className="mb-2 text-sm font-medium leading-5 text-frost-muted">
                  Окно игры
                </legend>
                <div className="grid gap-4 sm:grid-cols-2">
                  <Field label="Ширина, px" htmlFor="settings-default-width">
                    <Input
                      id="settings-default-width"
                      name="default-window-width"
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
                  <Field label="Высота, px" htmlFor="settings-default-height">
                    <Input
                      id="settings-default-height"
                      name="default-window-height"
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
                <div className="mt-3 border-t border-slate-800/60 pt-1">
                  <Switch
                    checked={form.fullscreen}
                    onChange={(fullscreen) => patchForm((previous) => ({ ...previous, fullscreen }))}
                    label="Полноэкранный режим"
                    description="Значение по умолчанию для новых сборок."
                    disabled={saving}
                  />
                </div>
              </fieldset>
            </div>
          </Card>

          <JavaSettingsCard />
        </div>

        <div className="space-y-5">
          <Card className="p-5">
            <CardHeader
              icon={Bookmark}
              title="Мои привычки"
              description="Переносит графику, сервера и ресурспаки в новые сборки."
            />
            <div className="mt-5 space-y-2">
              <p className="px-1 text-xs leading-relaxed text-frost-muted">
                Сохраните настройки игры, серверы и ресурспаки один раз — и каждая новая сборка (и
                сборка от друга) сразу будет с ними.
              </p>
              <Switch
                checked={form.habits.enabled}
                onChange={(enabled) =>
                  patchForm((previous) => ({
                    ...previous,
                    habits: { ...previous.habits, enabled },
                  }))
                }
                label="Автоприменение привычек"
                description="Применять сохранённые привычки к новым сборкам."
                disabled={saving}
              />
              {!form.habits.enabled ? (
                <p className="px-1 pb-1 text-xs leading-relaxed text-frost-muted">
                  Включите автоприменение — и ниже можно выбрать, что переносить.
                </p>
              ) : null}
              <div className="ml-1 space-y-0.5 border-l border-slate-800/70 pl-3">
                <Switch
                  checked={form.habits.applyOnCreate}
                  onChange={(applyOnCreate) =>
                    patchForm((previous) => ({
                      ...previous,
                      habits: { ...previous.habits, applyOnCreate },
                    }))
                  }
                  label="Применять к новым сборкам"
                  description="При создании сборки, установке модпака и получении сборки от друга."
                  disabled={saving || !form.habits.enabled}
                />
                <Switch
                  checked={form.habits.applyOnImport}
                  onChange={(applyOnImport) =>
                    patchForm((previous) => ({
                      ...previous,
                      habits: { ...previous.habits, applyOnImport },
                    }))
                  }
                  label="Применять при импорте"
                  description="К импортированным сборкам."
                  disabled={saving || !form.habits.enabled}
                />
              </div>

              <div className="border-t border-slate-800/60 pt-2">
                <div className="px-1 pb-1 text-xs font-medium text-frost-muted">
                  Что переносить
                </div>
                <Switch
                  checked={form.habits.applyOptions}
                  onChange={(applyOptions) =>
                    patchForm((previous) => ({
                      ...previous,
                      habits: { ...previous.habits, applyOptions },
                    }))
                  }
                  label="Настройки игры"
                  description="Графика, управление и язык."
                  disabled={saving || !form.habits.enabled}
                />
                <Switch
                  checked={form.habits.applyServers}
                  onChange={(applyServers) =>
                    patchForm((previous) => ({
                      ...previous,
                      habits: { ...previous.habits, applyServers },
                    }))
                  }
                  label="Список серверов"
                  description="Сохранённые серверы в игре."
                  disabled={saving || !form.habits.enabled}
                />
                <Switch
                  checked={form.habits.applyResourcepacks}
                  onChange={(applyResourcepacks) =>
                    patchForm((previous) => ({
                      ...previous,
                      habits: { ...previous.habits, applyResourcepacks },
                    }))
                  }
                  label="Ресурспаки"
                  description="Файлы ресурспаков; одноимённые заменяются."
                  disabled={saving || !form.habits.enabled}
                />
              </div>

              <div className="rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-4">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="min-w-0 flex-1 basis-48">
                    <div className="text-sm font-medium text-frost-text">Сохранённые привычки</div>
                    {habitsResource.loading && !habitsResource.data ? (
                      <p className="mt-1 text-xs text-frost-muted">Загрузка сохранённых привычек…</p>
                    ) : habitsResource.error ? (
                      <div className="mt-1 space-y-2 text-xs text-frost-danger">
                        <p>{habitsResource.error.message}</p>
                        <Button variant="ghost" size="sm" onClick={habitsResource.reload}>
                          Повторить
                        </Button>
                      </div>
                    ) : habitsResource.data ? (
                      <div className="mt-2 space-y-1 text-xs leading-relaxed text-frost-muted">
                        <div>
                          Сохранено {formatDate(habitsResource.data.capturedAt)} · сборка «
                          <span className="text-frost-muted">{habitsResource.data.sourceInstanceName}</span>
                          » · {formatBytes(habitsResource.data.sizeBytes)}
                        </div>
                        <div className="flex flex-wrap gap-1.5">
                          <Badge tone={habitsResource.data.optionsTxt ? "success" : "neutral"}>
                            Настройки игры: {habitsResource.data.optionsTxt ? "есть" : "нет"}
                          </Badge>
                          <Badge tone={habitsResource.data.serversDat ? "success" : "neutral"}>
                            Серверы: {habitsResource.data.serversDat ? "есть" : "нет"}
                          </Badge>
                          <Badge tone={habitsResource.data.resourcepackCount > 0 ? "success" : "neutral"}>
                            ресурспаков: {habitsResource.data.resourcepackCount}
                          </Badge>
                        </div>
                      </div>
                    ) : (
                      <p className="mt-1 text-xs leading-relaxed text-frost-muted">
                        Привычки ещё не сохранены. Откройте сборку → «Обзор» → «Сохранить в „Мои
                        привычки“».{" "}
                        <Link
                          to="/instances"
                          className="font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                        >
                          Перейти к сборкам
                        </Link>
                      </p>
                    )}
                  </div>
                </div>

                {habitsResource.data ? (
                  <div className="mt-4 space-y-3 border-t border-slate-800/60 pt-4">
                    <Field
                      label="Применить к сборке"
                      htmlFor="settings-habits-target"
                      hint="Для существующих сборок привычки применяются вручную."
                    >
                      <Select
                        id="settings-habits-target"
                        name="habits-target"
                        value={habitTargetId}
                        onChange={(event) => setHabitTargetId(event.target.value)}
                        disabled={habitApplyBusy || habitClearBusy || habitInstances.length === 0}
                      >
                        {habitInstances.length === 0 ? (
                          <option value="">Нет сборок</option>
                        ) : null}
                        {habitInstances.map((item) => (
                          <option key={item.id} value={item.id} disabled={item.running}>
                            {item.name} · Minecraft {item.minecraftVersion}
                            {item.running ? " (запущена)" : ""}
                          </option>
                        ))}
                      </Select>
                    </Field>
                    <div className="flex flex-wrap gap-2">
                      <Button
                        variant="secondary"
                        size="sm"
                        icon={Bookmark}
                        loading={habitApplyBusy}
                        disabled={
                          !habitTargetId ||
                          habitApplyBusy ||
                          habitClearBusy ||
                          Boolean(habitTarget?.running)
                        }
                        onClick={requestApplyHabits}
                      >
                        Применить к сборке
                      </Button>
                      <Button
                        variant="dangerGhost"
                        size="sm"
                        loading={habitClearBusy}
                        disabled={habitApplyBusy || habitClearBusy}
                        onClick={() => {
                          setHabitError(null);
                          setHabitConfirm("clear");
                        }}
                      >
                        Удалить привычки
                      </Button>
                    </div>
                    {habitTarget?.running ? (
                      <p className="text-xs text-frost-warning">
                        Сборка «{habitTarget.name}» запущена — остановите игру, чтобы применить привычки.
                      </p>
                    ) : null}
                  </div>
                ) : null}
              </div>

              <p className="px-1 text-xs leading-relaxed text-frost-muted">
                Переключатели действуют для новых сборок.
              </p>
            </div>
          </Card>

          <Card className="p-5">
            <CardHeader
              icon={Archive}
              title="Бэкапы миров"
              description="Если игра сломает мир или мод удалит постройки — вернёте мир за пару кликов."
            />
            <div className="mt-5 space-y-2">
              <Switch
                checked={form.backups.beforeLaunch}
                onChange={(beforeLaunch) =>
                  patchForm((previous) => ({
                    ...previous,
                    backups: { ...previous.backups, beforeLaunch },
                  }))
                }
                label="Бэкап перед запуском игры"
                description="Создавать копию миров перед стартом игры."
                disabled={saving}
              />
              <Switch
                checked={form.backups.beforeSync}
                onChange={(beforeSync) =>
                  patchForm((previous) => ({
                    ...previous,
                    backups: { ...previous.backups, beforeSync },
                  }))
                }
                label="Бэкап перед синхронизацией сборки"
                description="Создавать копию миров перед обновлением сборки от друга."
                disabled={saving}
              />

              <div className="border-t border-slate-800/60 pt-4">
                <Field
                  label="Хранить бэкапов на один мир"
                  htmlFor="settings-keep-per-world"
                  hint="От 1 до 100. Автоматические копии сверх лимита удаляются первыми; ручные бэкапы автоматически не удаляются."
                >
                  <Input
                    id="settings-keep-per-world"
                    name="backups-keep-per-world"
                    type="number"
                    min={1}
                    max={100}
                    step={1}
                    value={form.backups.keepPerWorld}
                    onChange={(event) => {
                      const parsed = Number(event.target.value);
                      patchForm((previous) => ({
                        ...previous,
                        backups: {
                          ...previous.backups,
                          keepPerWorld: Number.isFinite(parsed) ? Math.trunc(parsed) : 0,
                        },
                      }));
                    }}
                    className="w-32"
                    disabled={saving}
                  />
                </Field>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2 pt-2">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={FolderOpen}
                  onClick={() => openFolderSafe(joinPath(appInfo.dataDir, "backups"), "папку бэкапов")}
                  title="Открыть общую папку резервных копий миров"
                >
                  Открыть папку бэкапов
                </Button>
                <span className="text-xs text-frost-muted">
                  Ручные копии и восстановление — на вкладке «Миры и бэкапы» сборки.
                </span>
              </div>
            </div>
          </Card>
        </div>
      </div>

      <Card className="mt-5 p-5">
        <CardHeader
          icon={Info}
          title="О программе"
          description="Версия, папка данных и полезные ссылки."
        />
        <div className="mt-4 grid gap-5 md:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)]">
          <div>
            <dl className="divide-y divide-slate-800/60 text-sm">
              <div className="flex items-start justify-between gap-4 py-3 first:pt-0">
                <dt className="shrink-0 text-xs text-frost-muted">Версия</dt>
                <dd className="text-right font-mono text-xs text-frost-text">Frostborn {appInfo.version}</dd>
              </div>
              <div className="flex items-start justify-between gap-4 py-3">
                <dt className="shrink-0 text-xs text-frost-muted">Платформа</dt>
                <dd className="text-right text-sm text-frost-text">
                  {osLabel(appInfo.os)} · {archLabel(appInfo.arch)}
                </dd>
              </div>
              <div className="pt-3">
                <dt className="text-xs font-medium text-frost-muted">Папка данных</dt>
                <dd
                  className="mt-1 break-all font-mono text-xs leading-relaxed text-frost-muted"
                  title={appInfo.dataDir}
                >
                  {appInfo.dataDir}
                </dd>
              </div>
            </dl>

            <div className="mt-4 flex flex-wrap gap-2">
              <Button
                variant="secondary"
                size="sm"
                icon={FolderOpen}
                onClick={() => openFolderSafe(appInfo.dataDir, "папку данных")}
              >
                Открыть папку данных
              </Button>
              <Button
                variant="secondary"
                size="sm"
                icon={Copy}
                onClick={() => handleCopyDataDir(appInfo.dataDir)}
              >
                Копировать путь
              </Button>
            </div>
          </div>

          <div className="rounded-xl border border-slate-800/80 bg-frost-bg/30 p-4">
            <div className="text-xs font-medium text-frost-muted">Полезные ссылки</div>
            <p className="mt-1 text-xs leading-relaxed text-frost-muted">
              Официальные сайты источников контента и компонентов.
            </p>
            <div className="mt-3 flex flex-wrap gap-1.5">
              {Object.values(EXTERNAL_LINKS).map((link) => (
                <Button
                  key={link.url}
                  variant="ghost"
                  size="sm"
                  icon={ExternalLink}
                  onClick={() => openLinkSafe(link.url)}
                  title={`Открыть ${link.url} в браузере`}
                >
                  {link.label}
                </Button>
              ))}
            </div>
          </div>
        </div>
      </Card>

      <details
        open={devOpen}
        onToggle={(event) => setDevOpen(event.currentTarget.open)}
        className="group mt-5 rounded-2xl border border-slate-800/80 bg-frost-card/70 backdrop-blur-xl"
      >
        <summary className="flex cursor-pointer list-none items-center justify-between gap-3 rounded-2xl px-5 py-4 transition-colors hover:bg-white/[0.02] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 [&::-webkit-details-marker]:hidden">
          <span className="flex min-w-0 items-center gap-3">
            <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-frost-muted">
              <Code2 className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
            </span>
            <span className="min-w-0">
              <span className="block text-base font-semibold leading-6 tracking-tight text-frost-text">
                Для разработчиков
              </span>
              <span className="mt-0.5 block text-sm leading-relaxed text-frost-muted">
                Client ID, секреты входа и API-ключи. Обычному игроку это не нужно.
              </span>
            </span>
          </span>
          <ChevronDown
            className="h-4 w-4 shrink-0 text-frost-muted transition-transform duration-150 group-open:rotate-180"
            strokeWidth={1.9}
            aria-hidden="true"
          />
        </summary>
        <div className="border-t border-slate-800/60 p-5">
              <Card className="p-5">
                <CardHeader
                  icon={KeyRound}
                  title="Аккаунты и API"
                  description="Параметры интеграций. Секреты не показываются после сохранения."
                />
                <div className="mt-5 space-y-4">
                  <Field
                    label="Microsoft client ID"
                    htmlFor="settings-ms-client-id"
                    hint="Публичный ID приложения Microsoft для входа в аккаунт."
                  >
                    <Input
                      id="settings-ms-client-id"
                      name="microsoft-client-id"
                      value={form.microsoftClientId}
                      onChange={(event) =>
                        patchForm((previous) => ({
                          ...previous,
                          microsoftClientId: event.target.value,
                        }))
                      }
                      placeholder="Client ID приложения Microsoft"
                      className="font-mono text-xs"
                      spellCheck={false}
                      autoComplete="off"
                      disabled={saving}
                    />
                  </Field>
    
                  <div className="space-y-3 rounded-xl border border-slate-800/75 bg-frost-bg/25 p-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="text-xs font-medium text-frost-muted">
                        Приложение Ely.by
                      </div>
                      <Button
                        variant="ghost"
                        size="sm"
                        icon={ExternalLink}
                        onClick={() => openLinkSafe("https://account.ely.by/dev/applications")}
                        title="Открыть account.ely.by/dev/applications в браузере"
                      >
                        Регистрация приложения
                      </Button>
                    </div>
                    <Field label="Ely.by client ID" htmlFor="settings-ely-client-id">
                      <Input
                        id="settings-ely-client-id"
                        name="elyby-client-id"
                        value={form.elybyClientId}
                        onChange={(event) =>
                          patchForm((previous) => ({
                            ...previous,
                            elybyClientId: event.target.value,
                          }))
                        }
                        placeholder="clientId приложения Ely.by"
                        className="font-mono text-xs"
                        spellCheck={false}
                        autoComplete="off"
                        disabled={saving}
                      />
                    </Field>
                    <Field
                      label="Ely.by client secret"
                      htmlFor="settings-ely-secret"
                      hint="Секрет приложения Ely.by. Redirect URI: http://127.0.0.1."
                    >
                      <div className="relative">
                        <Input
                          id="settings-ely-secret"
                          name="elyby-client-secret"
                          type={showElySecret ? "text" : "password"}
                          value={elySecretInput}
                          onChange={(event) => {
                            setElySecretInput(event.target.value);
                            if (clearElySecret) setClearElySecret(false);
                            if (saveError) setSaveError(null);
                          }}
                          placeholder={
                            clearElySecret
                              ? "Секрет будет удалён после сохранения"
                              : config.elybyClientSecretSet
                                ? "Новый секрет заменит сохранённый"
                                : "Client secret Ely.by"
                          }
                          className="pr-10 font-mono text-xs"
                          spellCheck={false}
                          autoComplete="off"
                          disabled={saving || clearElySecret}
                        />
                        <button
                          type="button"
                          onClick={() => setShowElySecret((value) => !value)}
                          disabled={saving || clearElySecret || elySecretInput.length === 0}
                          className="absolute right-2 top-1/2 inline-flex h-7 w-7 -translate-y-1/2 items-center justify-center rounded-lg text-frost-muted transition-colors hover:bg-white/[0.05] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-40"
                          aria-label={showElySecret ? "Скрыть секрет Ely.by" : "Показать секрет Ely.by"}
                          title={showElySecret ? "Скрыть секрет" : "Показать секрет"}
                        >
                          {showElySecret ? (
                            <EyeOff className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                          ) : (
                            <Eye className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                          )}
                        </button>
                      </div>
                    </Field>
                    {config.elybyClientSecretSet && !clearElySecret ? (
                      <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-2 text-xs text-frost-muted">
                        <span>
                          Секрет сохранён:{" "}
                          <span className="font-mono text-frost-muted">{config.elybyClientSecretHint}</span>
                        </span>
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={saving}
                          onClick={() => {
                            setClearElySecret(true);
                            setElySecretInput("");
                            if (saveError) setSaveError(null);
                          }}
                        >
                          Сбросить секрет
                        </Button>
                      </div>
                    ) : clearElySecret ? (
                      <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-2 text-xs text-frost-warning">
                        <span>Секрет Ely.by будет удалён после сохранения настроек.</span>
                        <Button
                          variant="secondary"
                          size="sm"
                          disabled={saving}
                          onClick={() => setClearElySecret(false)}
                        >
                          Отменить
                        </Button>
                      </div>
                    ) : null}
                  </div>
    
                  <Field
                    label="CurseForge API key"
                    htmlFor="settings-cf-key"
                    hint="Нужен для поиска и установки контента с CurseForge."
                  >
                    <div className="relative">
                      <Input
                        id="settings-cf-key"
                        name="curseforge-api-key"
                        type={showCfKey ? "text" : "password"}
                        value={cfKeyInput}
                        onChange={(event) => {
                          setCfKeyInput(event.target.value);
                          if (clearCfKey) setClearCfKey(false);
                          if (saveError) setSaveError(null);
                        }}
                        placeholder={
                          clearCfKey
                            ? "Ключ будет удалён после сохранения"
                            : config.curseforgeApiKeySet
                              ? config.curseforgeApiKeyBuiltin
                                ? "Новый ключ заменит встроенный"
                                : "Новый ключ заменит сохранённый"
                              : "API-ключ CurseForge"
                        }
                        className="pr-10 font-mono text-xs"
                        spellCheck={false}
                        autoComplete="off"
                        disabled={saving || clearCfKey}
                      />
                      <button
                        type="button"
                        onClick={() => setShowCfKey((value) => !value)}
                        disabled={saving || clearCfKey || cfKeyInput.length === 0}
                        className="absolute right-2 top-1/2 inline-flex h-7 w-7 -translate-y-1/2 items-center justify-center rounded-lg text-frost-muted transition-colors hover:bg-white/[0.05] hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 disabled:cursor-not-allowed disabled:opacity-40"
                        aria-label={showCfKey ? "Скрыть API-ключ" : "Показать API-ключ"}
                        title={showCfKey ? "Скрыть ключ" : "Показать ключ"}
                      >
                        {showCfKey ? (
                          <EyeOff className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                        ) : (
                          <Eye className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                        )}
                      </button>
                    </div>
                  </Field>
    
                  {config.curseforgeApiKeySet && !clearCfKey ? (
                    <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-2 text-xs text-frost-muted">
                      <span className="inline-flex flex-wrap items-center gap-2">
                        <KeyRound className="h-4 w-4 text-frost-success" strokeWidth={1.9} aria-hidden="true" />
                        <span>
                          {config.curseforgeApiKeyBuiltin ? "Встроенный ключ активен: " : "Ключ сохранён: "}
                          <span className="font-mono text-frost-muted">{config.curseforgeApiKeyHint}</span>
                        </span>
                      </span>
                      {config.curseforgeApiKeyBuiltin ? (
                        <span className="text-frost-muted">Работает из коробки — можно заменить своим ключом.</span>
                      ) : (
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={saving}
                          onClick={() => {
                            setClearCfKey(true);
                            setCfKeyInput("");
                            if (saveError) setSaveError(null);
                          }}
                        >
                          Сбросить ключ
                        </Button>
                      )}
                    </div>
                  ) : clearCfKey ? (
                    <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-2 text-xs text-frost-warning">
                      <span>
                        {config.curseforgeApiKeyBuiltinAvailable
                          ? "Сохранённый ключ будет удалён — продолжит использоваться встроенный ключ."
                          : "Ключ CurseForge будет удалён после сохранения настроек."}
                      </span>
                      <Button variant="secondary" size="sm" disabled={saving} onClick={() => setClearCfKey(false)}>
                        Отменить
                      </Button>
                    </div>
                  ) : (
                    <div className="rounded-xl border border-slate-800/75 bg-frost-bg/35 px-4 py-3 text-xs leading-relaxed text-frost-muted">
                      Ключ не задан — CurseForge недоступен, каталог работает через Modrinth.
                    </div>
                  )}
                </div>
              </Card>
        </div>
      </details>

      {saveError ? (
        <div
          role="alert"
          className="mt-5 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
        >
          {saveError}
        </div>
      ) : null}

      <div className="sticky bottom-0 z-20 mt-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/80 bg-frost-sidebar/90 px-4 py-3 backdrop-blur-xl">
        <div className="flex flex-wrap items-center gap-2">
          <StatusPill tone={dirty ? "warning" : "neutral"}>
            {dirty ? "Есть несохранённые изменения" : "Все изменения сохранены"}
          </StatusPill>
          <span className="text-xs text-frost-muted">Применяются ко всем сборкам</span>
        </div>
        <div className="flex items-center gap-2">
          <Button variant="ghost" icon={RotateCcw} onClick={handleReset} disabled={!dirty || saving}>
            Сбросить
          </Button>
          <Button
            variant="primary"
            type="submit"
            icon={Save}
            loading={saving}
            disabled={!dirty}
          >
            Сохранить настройки
          </Button>
        </div>
      </div>
      </form>

      <ConfirmDialog
        open={habitConfirm === "apply"}
        title="Применить «Мои привычки»?"
        description={
          habitTarget ? (
            <>
              К сборке «<span className="font-medium text-frost-text">{habitTarget.name}</span>» будут
              применены сохранённые настройки и серверы, а ресурспаки дополнены файлами из снимка.
            </>
          ) : undefined
        }
        confirmLabel="Применить привычки"
        tone="primary"
        loading={habitApplyBusy}
        onConfirm={() => void handleApplyHabits()}
        onClose={() => {
          if (!habitApplyBusy) {
            setHabitConfirm(null);
            setHabitError(null);
          }
        }}
      >
        {habitError ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {habitError}
          </div>
        ) : null}
      </ConfirmDialog>

      <ConfirmDialog
        open={habitConfirm === "clear"}
        title="Удалить сохранённые привычки?"
        description="Настройки игры, серверы и ресурспаки из «Моих привычек» будут удалены. Настройки автоприменения останутся."
        confirmLabel="Удалить привычки"
        tone="danger"
        loading={habitClearBusy}
        onConfirm={() => void handleClearHabits()}
        onClose={() => {
          if (!habitClearBusy) {
            setHabitConfirm(null);
            setHabitError(null);
          }
        }}
      >
        {habitError ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {habitError}
          </div>
        ) : null}
      </ConfirmDialog>
    </div>
  );
}

function SettingsSkeleton() {
  return (
    <div className="grid items-start gap-5 xl:grid-cols-2">
      {Array.from({ length: 2 }).map((_, column) => (
        <div key={column} className="space-y-5">
          {Array.from({ length: column === 0 ? 1 : 2 }).map((__, index) => (
            <Card key={index} className="space-y-4 p-5">
              <div className="flex items-center gap-3">
                <Skeleton className="h-9 w-9 rounded-xl" />
                <div className="space-y-2">
                  <Skeleton className="h-4 w-40" />
                  <Skeleton className="h-3 w-64 max-w-full" />
                </div>
              </div>
              <Skeleton className="h-10 w-full rounded-xl" />
              <Skeleton className="h-10 w-full rounded-xl" />
              <Skeleton className="h-24 w-full rounded-xl" />
            </Card>
          ))}
        </div>
      ))}
    </div>
  );
}
