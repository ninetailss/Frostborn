import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ChevronLeft,
  ChevronRight,
  Download,
  FileArchive,
  Image,
  KeyRound,
  Layers,
  Package,
  RefreshCw,
  Search,
  Sparkles,
  Users,
  type LucideIcon,
} from "lucide-react";

import { PageHeader } from "../../components/layout/PageHeader";
import { Button } from "../../components/ui/Button";
import { Card } from "../../components/ui/Card";
import { Badge, EmptyState, ErrorState, Skeleton } from "../../components/ui/Feedback";
import { Input, Select } from "../../components/ui/Form";
import { Tabs, type TabItem } from "../../components/ui/Tabs";
import { useToast } from "../../components/ui/Toast";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import { cn, formatCompact, pluralize } from "../../lib/format";
import { api, toAppError } from "../../lib/ipc";
import type {
  CatalogProjectSummary,
  CatalogSource,
  CatalogSourceStatus,
  ContentType,
} from "../../lib/types";
import { CatalogIcon } from "./CatalogIcon";
import { ModpackImportModal } from "./ModpackImportModal";
import { ProjectModal, type CatalogProjectRef } from "./ProjectModal";

type CatalogTab = "mods" | "modpacks" | "resourcepacks" | "shaders";

const PAGE_SIZE = 20;

const CATALOG_TABS: TabItem<CatalogTab>[] = [
  { value: "mods", label: "Моды", icon: Package },
  { value: "modpacks", label: "Модпаки", icon: Layers },
  { value: "resourcepacks", label: "Ресурспаки", icon: Image },
  { value: "shaders", label: "Шейдеры", icon: Sparkles },
];

const TAB_INFO: Record<
  CatalogTab,
  {
    contentType: ContentType;
    icon: LucideIcon;
    searchPlaceholder: string;
    emptyTitle: string;
    emptyDescription: string;
  }
> = {
  mods: {
    contentType: "mod",
    icon: Package,
    searchPlaceholder: "Поиск модов по названию или описанию",
    emptyTitle: "Моды не найдены",
    emptyDescription: "Измените запрос или выберите другую сборку.",
  },
  modpacks: {
    contentType: "modpack",
    icon: Layers,
    searchPlaceholder: "Поиск модпаков",
    emptyTitle: "Модпаки не найдены",
    emptyDescription: "Измените запрос или импортируйте модпак из файла.",
  },
  resourcepacks: {
    contentType: "resourcepack",
    icon: Image,
    searchPlaceholder: "Поиск ресурспаков",
    emptyTitle: "Ресурспаки не найдены",
    emptyDescription: "Измените запрос или выберите другую сборку.",
  },
  shaders: {
    contentType: "shader",
    icon: Sparkles,
    searchPlaceholder: "Поиск шейдеров",
    emptyTitle: "Шейдеры не найдены",
    emptyDescription: "Измените запрос или выберите другую сборку.",
  },
};

function sourceLabel(source: CatalogSource): string {
  return source === "modrinth" ? "Modrinth" : "CurseForge";
}

const ProjectCard = memo(function ProjectCard({
  project,
  onOpen,
}: {
  project: CatalogProjectSummary;
  onOpen: (project: CatalogProjectSummary) => void;
}) {
  return (
    <Card className="flex flex-col p-4 transition-[border-color,transform] duration-150 ease-out hover:-translate-y-px hover:border-sky-400/30">
      <div className="flex items-start gap-3">
        <CatalogIcon iconUrl={project.iconUrl} title={project.title} size="sm" />
        <div className="min-w-0 flex-1">
          <div className="truncate text-sm font-semibold tracking-tight text-frost-text" title={project.title}>
            {project.title}
          </div>
          <div className="mt-0.5 truncate text-xs text-frost-muted">
            {project.author ?? "Неизвестный автор"}
          </div>
        </div>
        <Badge tone={project.source === "modrinth" ? "success" : "accent"}>
          {sourceLabel(project.source)}
        </Badge>
      </div>

      <p className="mt-3 line-clamp-2 min-h-[2.5rem] text-xs leading-relaxed text-frost-muted" title={project.description}>
        {project.description || "Описание не указано."}
      </p>

      <div className="mt-3 flex flex-wrap gap-1.5">
        {project.categories.slice(0, 3).map((category) => (
          <Badge key={category} tone="neutral">
            {category}
          </Badge>
        ))}
      </div>

      <div className="mt-3 flex items-center gap-3 text-[11px] text-frost-muted/80">
        <span className="inline-flex items-center gap-1">
          <Download className="h-3.5 w-3.5" strokeWidth={1.9} aria-hidden="true" />
          {formatCompact(project.downloads)}
        </span>
        <span className="inline-flex items-center gap-1">
          <Users className="h-3.5 w-3.5" strokeWidth={1.9} aria-hidden="true" />
          {formatCompact(project.follows)}
        </span>
      </div>

      <Button variant="secondary" size="sm" className="mt-4 w-full" onClick={() => onOpen(project)}>
        Подробнее
      </Button>
    </Card>
  );
});

function CatalogCardSkeleton() {
  return (
    <Card className="space-y-3 p-4">
      <div className="flex items-start gap-3">
        <Skeleton className="h-10 w-10 rounded-xl" />
        <div className="flex-1 space-y-2">
          <Skeleton className="h-4 w-2/3" />
          <Skeleton className="h-3 w-1/3" />
        </div>
      </div>
      <Skeleton className="h-3 w-full" />
      <Skeleton className="h-3 w-4/5" />
      <Skeleton className="h-8 w-full rounded-xl" />
    </Card>
  );
}

export function CatalogPage() {
  const { push } = useToast();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();

  const [activeTab, setActiveTab] = useState<CatalogTab>("mods");
  const [searchInput, setSearchInput] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [sourceFilter, setSourceFilter] = useState<"all" | "modrinth" | "curseforge">("all");
  const [offset, setOffset] = useState(0);
  const [instanceId, setInstanceId] = useState("");
  const [instanceTouched, setInstanceTouched] = useState(false);
  const [selectedProject, setSelectedProject] = useState<CatalogProjectRef | null>(null);
  const [importingPath, setImportingPath] = useState<string | null>(null);
  const [pickingImport, setPickingImport] = useState(false);

  const meta = TAB_INFO[activeTab];
  const contentType = meta.contentType;

  const instancesResource = useResource(() => api.listInstances(), []);
  useDataChanged(["instances"], instancesResource.reload);
  const instances = instancesResource.data?.instances ?? [];

  const statusesResource = useResource<CatalogSourceStatus[]>(() => api.catalogSourcesStatus(), []);
  useDataChanged(["config"], statusesResource.reload);

  const searchResource = useResource(
    () =>
      api.catalogSearch({
        contentType,
        query: debouncedQuery,
        instanceId: instanceId || undefined,
        sourceFilter,
        offset,
        limit: PAGE_SIZE,
      }),
    [contentType, debouncedQuery, instanceId, sourceFilter, offset],
  );
  useDataChanged(["config"], searchResource.reload);

  const queryInstance = searchParams.get("instance") ?? "";
  useEffect(() => {
    if (!queryInstance) return;
    setInstanceId(queryInstance);
    setInstanceTouched(true);
    setActiveTab("mods");
  }, [queryInstance]);

  useEffect(() => {
    if (activeTab === "modpacks") return;
    if (instances.length === 0) return;
    if (instanceId && !instances.some((instance) => instance.id === instanceId)) {
      setInstanceId(instances[0].id);
      setInstanceTouched(false);
      return;
    }
    if (!instanceId && !instanceTouched) {
      setInstanceId(instances[0].id);
    }
  }, [instances, instanceId, instanceTouched, activeTab]);

  const handleTabChange = (next: CatalogTab) => {
    setActiveTab(next);
    if (next === "modpacks") {
      setInstanceId("");
      setInstanceTouched(false);
    } else if (!instanceId && instances.length > 0) {
      setInstanceId(instances[0].id);
      setInstanceTouched(false);
    }
  };

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchInput.trim());
      setOffset(0);
    }, 350);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  useEffect(() => {
    setOffset(0);
  }, [activeTab, sourceFilter, instanceId]);

  const data = searchResource.data;
  const items = data?.items ?? [];
  const statuses = data?.statuses ?? statusesResource.data ?? [];
  const cfStatus = statuses.find((status) => status.source === "curseforge") ?? null;
  const modrinthMessage =
    data?.statuses.find((status) => status.source === "modrinth")?.message ?? null;
  const targetInstance = instances.find((instance) => instance.id === instanceId) ?? null;
  const initialLoading = searchResource.loading && !data;

  const totalPages = data ? Math.max(1, Math.ceil(data.total / PAGE_SIZE)) : 1;
  const currentPage = Math.floor(offset / PAGE_SIZE) + 1;

  const handlePickModpack = async () => {
    if (pickingImport) return;
    setPickingImport(true);
    try {
      const selected = await open({
        multiple: false,
        directory: false,
        title: "Выберите файл модпака",
        filters: [{ name: "Модпак (.mrpack, .zip)", extensions: ["mrpack", "zip"] }],
      });
      if (typeof selected === "string" && selected.trim()) {
        setImportingPath(selected);
      }
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось открыть выбор файла",
        description: toAppError(reason).message,
      });
    } finally {
      setPickingImport(false);
    }
  };

  const handleModpackImported = (created: { id: string; name: string }) => {
    setImportingPath(null);
    push({
      tone: "success",
      title: "Модпак импортирован",
      description: `Сборка «${created.name}» создана. Файлы игры подготовятся при первом запуске.`,
    });
    navigate(`/instances/${created.id}`);
  };

  const emptyDescription = useMemo(() => {
    if (debouncedQuery) return meta.emptyDescription;
    if (cfStatus && !cfStatus.enabled) {
      return `${meta.emptyDescription} CurseForge сейчас недоступен.`;
    }
    return meta.emptyDescription;
  }, [debouncedQuery, meta.emptyDescription, cfStatus]);

  const openProject = useCallback((project: CatalogProjectSummary) => {
    setSelectedProject({
      source: project.source,
      id: project.id,
      contentType: project.projectType,
      summary: project,
    });
  }, []);

  return (
    <div>
      <PageHeader
        title="Каталог контента"
        description="Моды, модпаки, ресурспаки и шейдеры из Modrinth и CurseForge."
        actions={
          <Button
            variant="secondary"
            icon={FileArchive}
            loading={pickingImport}
            disabled={pickingImport}
            onClick={() => void handlePickModpack()}
            title="Импортировать модпак из файла"
          >
            Импорт модпака
          </Button>
        }
      />

      {cfStatus ? (
        cfStatus.enabled ? (
          <div className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/80 bg-frost-card/60 px-4 py-3 text-[13px] text-frost-muted">
            <span className="inline-flex items-center gap-2.5">
              <span className="h-2 w-2 shrink-0 rounded-full bg-frost-success" aria-hidden="true" />
              <span>Modrinth и CurseForge активны.</span>
            </span>
            <Link
              to="/settings"
              className="rounded-md text-xs font-medium text-sky-300 transition-colors hover:text-sky-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
            >
              Настройки
            </Link>
          </div>
        ) : (
          <div
            className={cn(
              "mb-5 flex flex-wrap items-center justify-between gap-3 rounded-2xl border px-4 py-3 text-[13px] leading-relaxed text-frost-muted",
              cfStatus.reason === "CURSEFORGE_KEY_INVALID"
                ? "border-frost-warning/25 bg-frost-warning/[0.05]"
                : "border-sky-400/15 bg-sky-400/[0.05]",
            )}
          >
            <span className="flex min-w-0 items-start gap-2.5">
              <KeyRound
                className={cn(
                  "mt-0.5 h-4 w-4 shrink-0",
                  cfStatus.reason === "CURSEFORGE_KEY_INVALID" ? "text-frost-warning" : "text-sky-300",
                )}
                strokeWidth={1.9}
                aria-hidden="true"
              />
              <span>
                {cfStatus.message ??
                  "CurseForge отключён: добавьте API-ключ в Общих настройках."}
              </span>
            </span>
            <Link
              to="/settings"
              className="shrink-0 rounded-md text-xs font-medium text-sky-300 transition-colors hover:text-sky-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
            >
              Открыть настройки
            </Link>
          </div>
        )
      ) : null}

      {modrinthMessage ? (
        <div className="mb-5 flex items-start gap-2.5 rounded-2xl border border-frost-warning/25 bg-frost-warning/[0.05] px-4 py-3 text-xs leading-relaxed text-frost-warning">
          <RefreshCw className="mt-0.5 h-4 w-4 shrink-0" strokeWidth={1.9} aria-hidden="true" />
          <span>{modrinthMessage}</span>
        </div>
      ) : null}

      <Card className="overflow-hidden">
        <div className="px-5 pt-4">
          <Tabs
            tabs={CATALOG_TABS}
            value={activeTab}
            onChange={handleTabChange}
            ariaLabel="Типы контента каталога"
          />
        </div>

        <div className="flex flex-wrap items-center gap-2.5 border-b border-slate-800/60 px-5 py-3.5">
          <div className="relative min-w-[200px] flex-1 sm:max-w-md">
            <Search
              className="pointer-events-none absolute left-3 top-1/2 z-10 h-4 w-4 -translate-y-1/2 text-frost-muted/70"
              strokeWidth={1.9}
              aria-hidden="true"
            />
            <Input
              value={searchInput}
              onChange={(event) => setSearchInput(event.target.value)}
              placeholder={meta.searchPlaceholder}
              className="pl-9"
              aria-label={meta.searchPlaceholder}
            />
          </div>
          <Select
            value={sourceFilter}
            onChange={(event) =>
              setSourceFilter(event.target.value as "all" | "modrinth" | "curseforge")
            }
            aria-label="Источник контента"
            title="Источник контента"
            className="w-40 shrink-0"
          >
            <option value="all">Все источники</option>
            <option value="modrinth">Modrinth</option>
            <option value="curseforge" disabled={cfStatus ? !cfStatus.enabled : false}>
              CurseForge{cfStatus && !cfStatus.enabled ? " (нет)" : ""}
            </option>
          </Select>
          <label className="ml-auto flex items-center gap-2 text-[11px] text-frost-muted/80">
            <span className="hidden shrink-0 sm:inline">Сборка:</span>
            <Select
              value={instanceId}
              onChange={(event) => {
                setInstanceId(event.target.value);
                setInstanceTouched(true);
              }}
              aria-label="Фильтр по сборке"
              title="Необязательный фильтр по версии Minecraft и загрузчику сборки"
              className="w-40 sm:w-44"
            >
              <option value="">Без привязки</option>
              {instances.map((instance) => (
                <option key={instance.id} value={instance.id}>
                  {instance.name} · {instance.minecraftVersion}
                </option>
              ))}
            </Select>
          </label>
        </div>

        <div className="p-5 sm:p-6">
          {searchResource.error && !data ? (
            <ErrorState
              error={searchResource.error}
              onRetry={searchResource.reload}
              title="Не удалось выполнить поиск по каталогу"
            />
          ) : initialLoading ? (
            <div className="grid gap-4 [grid-template-columns:repeat(auto-fill,minmax(260px,1fr))]">
              {Array.from({ length: 6 }).map((_, index) => (
                <CatalogCardSkeleton key={index} />
              ))}
            </div>
          ) : items.length === 0 ? (
            <EmptyState
              icon={meta.icon}
              title={debouncedQuery ? meta.emptyTitle : "Ничего не найдено"}
              description={emptyDescription}
              action={
                activeTab === "modpacks" ? (
                  <Button
                    variant="secondary"
                    icon={FileArchive}
                    loading={pickingImport}
                    onClick={() => void handlePickModpack()}
                  >
                    Импорт модпака
                  </Button>
                ) : searchInput ? (
                  <Button variant="secondary" onClick={() => setSearchInput("")}>
                    Сбросить поиск
                  </Button>
                ) : undefined
              }
            />
          ) : (
            <>
              {searchResource.error ? (
                <div className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-frost-warning/25 bg-frost-warning/[0.06] px-3.5 py-2.5 text-xs text-frost-warning">
                  <span>Не удалось обновить результаты: {searchResource.error.message}</span>
                  <Button variant="ghost" size="sm" onClick={searchResource.reload}>
                    Повторить
                  </Button>
                </div>
              ) : null}
              <div className="grid gap-4 [grid-template-columns:repeat(auto-fill,minmax(260px,1fr))]">
                {items.map((project) => (
                  <ProjectCard
                    key={`${project.source}-${project.id}`}
                    project={project}
                    onOpen={openProject}
                  />
                ))}
              </div>

              <div className="mt-5 flex flex-wrap items-center justify-between gap-3 border-t border-slate-800/60 pt-4 text-xs text-frost-muted">
                <span>
                  Показано {items.length} из {formatCompact(data?.total ?? items.length)}
                  {searchResource.loading ? " · обновление…" : ""}
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    variant="secondary"
                    size="sm"
                    icon={ChevronLeft}
                    disabled={offset === 0 || searchResource.loading}
                    onClick={() => setOffset((value) => Math.max(0, value - PAGE_SIZE))}
                  >
                    Назад
                  </Button>
                  <span className="min-w-[92px] text-center">
                    Стр. {currentPage} из {totalPages}
                  </span>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={offset + PAGE_SIZE >= (data?.total ?? 0) || searchResource.loading}
                    onClick={() => setOffset((value) => value + PAGE_SIZE)}
                  >
                    Вперёд
                    <ChevronRight className="h-3.5 w-3.5" strokeWidth={2} aria-hidden="true" />
                  </Button>
                </div>
              </div>
            </>
          )}
        </div>
      </Card>

      <p className="mt-4 px-1 text-xs leading-relaxed text-frost-muted/70">
        {instances.length === 0
          ? "Создайте сборку на экране «Сборки», чтобы подбирать контент под её версию Minecraft и загрузчик."
          : "Совместимость версий учитывает выбранную сборку."}{" "}
        {items.length > 0 && debouncedQuery.length > 0
          ? `По запросу «${debouncedQuery}» найдено: ${items.length} ${pluralize(items.length, ["проект", "проекта", "проектов"])}.`
          : ""}
      </p>

      <ProjectModal
        project={selectedProject}
        targetInstance={targetInstance}
        hasInstances={instances.length > 0}
        onClose={() => setSelectedProject(null)}
        onInstalled={() => undefined}
        onModpackInstalled={(created) => navigate(`/instances/${created.id}`)}
      />

      {importingPath ? (
        <ModpackImportModal
          filePath={importingPath}
          onClose={() => setImportingPath(null)}
          onImported={handleModpackImported}
        />
      ) : null}
    </div>
  );
}
