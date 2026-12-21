import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  Download,
  Layers,
  Loader2,
  RefreshCw,
} from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Badge, EmptyState } from "../../components/ui/Feedback";
import { Field, Select } from "../../components/ui/Form";
import { Modal } from "../../components/ui/Modal";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useResource } from "../../hooks/useResource";
import { cn, formatBytes, formatCompact, formatDate, loaderLabel } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import type {
  CatalogProjectDetails,
  CatalogProjectSummary,
  CatalogSource,
  CatalogVersion,
  ContentType,
  InstanceDetail,
} from "../../lib/types";
import { CatalogIcon } from "./CatalogIcon";

export interface CatalogProjectRef {
  source: CatalogSource;
  id: string;
  contentType: ContentType;
  summary: CatalogProjectSummary;
}

function stripMarkup(raw: string): string {
  return raw
    .replace(/```[\s\S]*?```/g, "")
    .replace(/!\[[^\]]*\]\([^)]*\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/p>/gi, "\n\n")
    .replace(/<[^>]+>/g, "")
    .replace(/^#{1,6}\s*/gm, "")
    .replace(/^>\s?/gm, "")
    .replace(/^[-*]\s+/gm, "• ")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/&nbsp;/g, " ")
    .replace(/&amp;/g, "&")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    // Эмодзи и декоративные символы в описании — лишний шум для интерфейса.
    .replace(/[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{FE0F}\u{200D}]/gu, "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .replace(/[ \t]{2,}/g, " ")
    .trim();
}

function shortText(raw: string, limit: number): string {
  if (raw.length <= limit) return raw;
  return `${raw.slice(0, limit).trimEnd()}…`;
}

function versionChannelLabel(kind: string): string {
  switch (kind) {
    case "release":
      return "Релиз";
    case "beta":
      return "Бета";
    case "alpha":
      return "Альфа";
    default:
      return kind;
  }
}

export function ProjectModal({
  project,
  targetInstance,
  hasInstances,
  onClose,
  onInstalled,
  onModpackInstalled,
}: {
  project: CatalogProjectRef | null;
  targetInstance: InstanceDetail | null;
  hasInstances: boolean;
  onClose: () => void;
  onInstalled: () => void;
  onModpackInstalled: (instance: InstanceDetail) => void;
}) {
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const [selectedVersionId, setSelectedVersionId] = useState("");
  const [installTaskId, setInstallTaskId] = useState<string | null>(null);
  const [installing, setInstalling] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [errorDetails, setErrorDetails] = useState<string | null>(null);

  const isModpack = project?.contentType === "modpack";
  const detailsResource = useResource<CatalogProjectDetails | null>(
    () =>
      project
        ? api.catalogGetProject(project.source, project.id, project.contentType)
        : Promise.resolve(null),
    [project?.source, project?.id, project?.contentType],
  );
  const versionsResource = useResource<CatalogVersion[]>(
    () =>
      project
        ? api.catalogListVersions({
            source: project.source,
            projectId: project.id,
            instanceId: targetInstance?.id,
            contentType: project.contentType,
          })
        : Promise.resolve([]),
    [project?.source, project?.id, project?.contentType, targetInstance?.id, isModpack],
  );

  useEffect(() => {
    setSelectedVersionId("");
    setInstalling(false);
    setInstallTaskId(null);
    setCancelling(false);
    setError(null);
    setErrorDetails(null);
  }, [project?.source, project?.id, project?.contentType]);

  const versions = versionsResource.data ?? [];

  useEffect(() => {
    if (versions.length === 0) {
      if (selectedVersionId) setSelectedVersionId("");
      return;
    }
    if (!versions.some((version) => version.id === selectedVersionId)) {
      setSelectedVersionId(versions[0].id);
    }
  }, [versions, selectedVersionId]);

  const selectedVersion = useMemo(
    () => versions.find((version) => version.id === selectedVersionId) ?? null,
    [versions, selectedVersionId],
  );
  const requiredDependencies = useMemo(
    () =>
      (selectedVersion?.dependencies ?? []).filter(
        (dependency) => dependency.dependencyType === "required",
      ),
    [selectedVersion],
  );
  const optionalDependencies = useMemo(
    () =>
      (selectedVersion?.dependencies ?? []).filter(
        (dependency) => dependency.dependencyType !== "required",
      ),
    [selectedVersion],
  );

  const progress = installTaskId ? tasks[installTaskId] : undefined;
  const details = detailsResource.data;
  const summary = details ?? project?.summary ?? null;
  const descriptionText = useMemo(() => {
    if (isModpack) return "";
    const raw = details?.body || project?.summary.description || "";
    return stripMarkup(raw);
  }, [details?.body, project?.summary.description, isModpack]);
  const headerDescription = useMemo(() => {
    const raw = project?.summary.description || summary?.description || "";
    const cleaned = stripMarkup(raw);
    if (isModpack) return shortText(cleaned || "Модпак из каталога.", 160);
    return shortText(cleaned || "Описание проекта.", 160);
  }, [project?.summary.description, summary?.description, isModpack]);

  const handleInstall = async () => {
    if (!project || !selectedVersion || installing) return;
    if (!isModpack && !targetInstance) return;
    const nextTaskId = crypto.randomUUID();
    setInstalling(true);
    setInstallTaskId(nextTaskId);
    setCancelling(false);
    setError(null);
    setErrorDetails(null);
    try {
      if (isModpack) {
        const created = await api.catalogInstallModpack(
          project.source,
          project.id,
          selectedVersion.id,
          null,
          nextTaskId,
        );
        push({
          tone: "success",
          title: "Модпак установлен",
          description: `Сборка «${created.name}» создана.`,
        });
        onModpackInstalled(created);
        onClose();
        return;
      }
      const instance = targetInstance;
      if (!instance) return;
      const result = await api.catalogInstall(
        instance.id,
        project.source,
        project.contentType,
        project.id,
        selectedVersion.id,
        nextTaskId,
      );
      const installedTotal = result.installedFiles.length;
      const depsTotal = result.dependenciesInstalled.length;
      push({
        tone: "success",
        title: "Контент установлен",
        description: `Установлено файлов: ${installedTotal}${
          depsTotal > 0 ? `, зависимостей: ${depsTotal}` : ""
        }. Сборка: «${instance.name}».`,
      });
      onInstalled();
      onClose();
    } catch (reason) {
      const appError = toAppError(reason);
      if (appError.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Установка отменена" });
        setError(
          isModpack
            ? "Установка отменена. Новая сборка не создана."
            : "Установка отменена. Целевые каталоги не изменены.",
        );
      } else {
        // Показываем понятный текст; технические подробности — под спойлером.
        setError(appError.message);
        setErrorDetails(appError.details ?? null);
      }
    } finally {
      setInstalling(false);
      setInstallTaskId(null);
      setCancelling(false);
    }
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

  const handleClose = () => {
    if (!installing) onClose();
  };

  const iconUrl = summary?.iconUrl ?? project?.summary.iconUrl ?? null;
  const title = summary?.title ?? project?.summary.title ?? "Проект";
  const sourceLabel = (project?.source ?? summary?.source) === "modrinth" ? "Modrinth" : "CurseForge";
  const versionsLoading = versionsResource.loading && !versionsResource.data;
  const installDisabled =
    installing ||
    versionsLoading ||
    !selectedVersion ||
    versionsResource.loading ||
    (!isModpack && (!targetInstance || targetInstance.running));

  return (
    <Modal
      open={Boolean(project)}
      onClose={handleClose}
      title={title}
      description={headerDescription}
      size="lg"
      closeOnOverlay={!installing}
      hideCloseButton={installing}
      footer={
        <>
          <Button variant="secondary" onClick={handleClose} disabled={installing}>
            Закрыть
          </Button>
          <Button
            variant="primary"
            icon={Download}
            loading={installing}
            disabled={installDisabled}
            onClick={() => void handleInstall()}
          >
            {error
              ? "Повторить установку"
              : isModpack
                ? "Установить"
                : targetInstance
                  ? `Установить в «${targetInstance.name}»`
                  : hasInstances
                    ? "Выберите сборку в каталоге"
                    : "Нет сборок"}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-start gap-3">
          <CatalogIcon iconUrl={iconUrl} title={title} />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <Badge tone="neutral">{sourceLabel}</Badge>
              <span className="text-xs text-frost-muted">
                {summary?.author ? `${summary.author} · ` : ""}
                {formatCompact(summary?.downloads ?? 0)} загрузок
              </span>
            </div>
            {summary && summary.categories.length > 0 ? (
              <div className="mt-2 flex flex-wrap gap-1.5">
                {summary.categories.slice(0, 6).map((category) => (
                  <Badge key={category} tone="neutral">
                    {category}
                  </Badge>
                ))}
              </div>
            ) : null}
          </div>
          <Button
            variant="ghost"
            size="iconSm"
            aria-label="Обновить данные проекта"
            title="Обновить данные проекта"
            onClick={() => {
              detailsResource.reload();
              versionsResource.reload();
            }}
          >
            <RefreshCw className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
          </Button>
        </div>

        {!isModpack ? (
          detailsResource.loading && !details ? (
            <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-3 text-xs text-frost-muted">
              <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
              Загрузка описания проекта…
            </div>
          ) : detailsResource.error && !details ? (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.05] px-4 py-3 text-xs text-frost-danger">
              <span className="min-w-0 flex-1">Не удалось загрузить описание: {detailsResource.error.message}</span>
              <Button variant="ghost" size="sm" icon={RefreshCw} onClick={detailsResource.reload}>
                Повторить
              </Button>
            </div>
          ) : descriptionText ? (
            <details className="group rounded-xl border border-slate-800/80 bg-frost-bg/30">
              <summary className="flex cursor-pointer list-none items-center justify-between gap-2 rounded-xl px-4 py-3 text-sm font-medium text-frost-muted transition-colors hover:text-frost-text focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70 [&::-webkit-details-marker]:hidden">
                <span>Полное описание</span>
                <ChevronDown
                  className="h-4 w-4 shrink-0 transition-transform duration-150 group-open:rotate-180"
                  strokeWidth={1.9}
                  aria-hidden="true"
                />
              </summary>
              <div className="max-h-72 overflow-y-auto whitespace-pre-line border-t border-slate-800/60 px-4 py-3 text-sm leading-relaxed text-frost-muted">
                {descriptionText}
              </div>
            </details>
          ) : null
        ) : null}

        {isModpack ? (
          <div className="flex items-start gap-2 rounded-xl border border-sky-400/20 bg-sky-400/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-muted">
            <Layers className="mt-0.5 h-4 w-4 shrink-0 text-sky-300" strokeWidth={1.9} aria-hidden="true" />
            <span>Будет создана новая сборка: загрузчик и файлы установятся автоматически.</span>
          </div>
        ) : !targetInstance ? (
          <div className="flex items-start gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
            <span>
              {hasInstances
                ? "Целевая сборка не выбрана. Выберите сборку в панели каталога, чтобы установить контент."
                : "Сначала создайте сборку на экране «Сборки» — тогда контент можно будет установить."}
            </span>
          </div>
        ) : targetInstance.running ? (
          <div className="flex items-start gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
            <span>Сборка «{targetInstance.name}» запущена. Остановите игру, чтобы устанавливать контент.</span>
          </div>
        ) : (
          <div className="flex flex-wrap gap-x-4 gap-y-1 rounded-xl border border-slate-800/80 bg-frost-bg/30 px-4 py-3 text-xs text-frost-muted">
            <span>
              Целевая сборка: <span className="text-frost-muted">{targetInstance.name}</span>
            </span>
            <span>Minecraft {targetInstance.minecraftVersion}</span>
            <span>
              {loaderLabel(targetInstance.loader.kind)}
              {targetInstance.loader.version ? ` ${targetInstance.loader.version}` : ""}
            </span>
          </div>
        )}

        {versionsLoading ? (
          <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-4 py-4 text-xs text-frost-muted">
            <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
            Загрузка версий…
          </div>
        ) : versionsResource.error ? (
          <div className="space-y-3 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-xs text-frost-danger">
            <div className="break-words">
              {versionsResource.error.message}
              {versionsResource.error.details ? ` (${versionsResource.error.details})` : ""}
            </div>
            <Button variant="secondary" size="sm" icon={RefreshCw} onClick={versionsResource.reload}>
              Повторить
            </Button>
          </div>
        ) : versions.length === 0 ? (
          <EmptyState
            compact
            icon={Layers}
            title={isModpack ? "Нет доступных версий" : "Нет совместимых версий"}
            description={
              isModpack
                ? "У этого модпака пока нет версий для установки."
                : targetInstance
                  ? `Для сборки «${targetInstance.name}» (Minecraft ${targetInstance.minecraftVersion}) подходящих версий нет.`
                  : "Выберите сборку, чтобы проверить совместимость версий."
            }
          />
        ) : (
          <>
            <Field
              label={isModpack ? "Версия модпака" : "Версия для установки"}
              htmlFor="catalog-version-select"
              hint={isModpack ? `Доступно версий: ${versions.length}.` : `Совместимых версий: ${versions.length}.`}
            >
              <Select
                id="catalog-version-select"
                name="catalog-version"
                value={selectedVersionId}
                onChange={(event) => {
                  setSelectedVersionId(event.target.value);
                  if (error) setError(null);
                }}
                disabled={installing}
              >
                {versions.map((version) => (
                  <option key={version.id} value={version.id}>
                    {version.versionNumber} · {versionChannelLabel(version.versionType)}
                    {version.datePublished ? ` · ${formatDate(version.datePublished)}` : ""}
                  </option>
                ))}
              </Select>
            </Field>

            {selectedVersion ? (
              <div className="rounded-xl border border-slate-800/80 bg-frost-bg/30 px-4 py-3">
                <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                  <span className="font-medium text-frost-text">
                    Версия {selectedVersion.versionNumber}
                    <span className="ml-2 font-normal text-frost-muted">
                      {versionChannelLabel(selectedVersion.versionType)}
                    </span>
                  </span>
                  <span className="text-xs text-frost-muted">
                    {formatBytes(selectedVersion.file.size)}
                  </span>
                </div>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {selectedVersion.gameVersions.slice(0, 8).map((value) => (
                    <Badge key={`mc-${value}`} tone="neutral">
                      MC {value}
                    </Badge>
                  ))}
                  {selectedVersion.loaders.map((value) => (
                    <Badge key={`loader-${value}`} tone="accent">
                      {value}
                    </Badge>
                  ))}
                </div>
                {!isModpack ? (
                  <>
                    <div
                      className={cn(
                        "mt-2 flex items-start gap-2 text-xs leading-relaxed",
                        requiredDependencies.length > 0 ? "text-frost-muted" : "text-frost-muted",
                      )}
                    >
                      <CheckCircle2
                        className="mt-0.5 h-4 w-4 shrink-0 text-frost-success"
                        strokeWidth={1.9}
                        aria-hidden="true"
                      />
                      <span>
                        {requiredDependencies.length > 0
                          ? `Обязательных зависимостей: ${requiredDependencies.length} — установятся автоматически.`
                          : "Обязательных зависимостей нет."}
                        {optionalDependencies.length > 0
                          ? ` Дополнительных: ${optionalDependencies.length}.`
                          : ""}
                      </span>
                    </div>
                    {targetInstance &&
                    project?.contentType === "mod" &&
                    targetInstance.loader.kind === "vanilla" ? (
                      <div className="mt-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-4 py-3 text-xs leading-relaxed text-frost-warning">
                        Сборка использует Vanilla без модового загрузчика — установленный мод не будет
                        загружен игрой. Выберите Fabric, Quilt, Forge или NeoForge в настройках запуска
                        сборки.
                      </div>
                    ) : null}
                  </>
                ) : null}
              </div>
            ) : null}
          </>
        )}

        {progress && installing ? (
          <TaskProgressView task={progress} onCancel={cancelInstall} cancelling={cancelling} />
        ) : null}

        {error ? (
          <div
            role="alert"
            className="space-y-3 rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            <div className="break-words">{error}</div>
            {errorDetails ? (
              <details className="text-xs text-frost-danger/80">
                <summary className="cursor-pointer select-none rounded-md focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70">
                  Технические подробности
                </summary>
                <div className="mt-1 break-all font-mono leading-relaxed">{errorDetails}</div>
              </details>
            ) : null}
            <Button
              variant="secondary"
              size="sm"
              icon={RefreshCw}
              loading={installing}
              disabled={installDisabled}
              onClick={() => void handleInstall()}
            >
              Повторить
            </Button>
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
