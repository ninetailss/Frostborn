import { useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  CheckCircle2,
  FileArchive,
  Layers,
  Loader2,
  Play,
  Sparkles,
  Wand2,
} from "lucide-react";

import { Button } from "../../components/ui/Button";
import { Card } from "../../components/ui/Card";
import { TaskProgressView } from "../../components/ui/TaskProgressView";
import { useToast } from "../../components/ui/Toast";
import { useTaskProgress } from "../../context/TaskProgressContext";
import { useResource } from "../../hooks/useResource";
import { api, toAppError } from "../../lib/ipc";

const OPTIMIZATION_MODS = [
  { id: "AANobbMI", title: "Sodium" },
  { id: "YL57xq9U", title: "Iris Shaders" },
  { id: "gvQqBUqZ", title: "Lithium" },
] as const;

export interface QuickStartProps {
  hasAccount: boolean;
  onCreateManual: () => void;
}

/** Три сценария быстрого старта на пустом экране «Сборок». */
export function QuickStart({ hasAccount, onCreateManual }: QuickStartProps) {
  const navigate = useNavigate();
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const versionsResource = useResource(() => api.listMinecraftVersions(), []);
  const [busy, setBusy] = useState<"vanilla" | "fabric" | null>(null);
  const [optimize, setOptimize] = useState(true);
  const [taskId, setTaskId] = useState<string | null>(null);
  const [statusText, setStatusText] = useState<string | null>(null);
  const progress = taskId ? tasks[taskId] : undefined;

  const latest = useMemo(() => {
    const all = versionsResource.data?.versions ?? [];
    return all.find((item) => item.versionType === "release") ?? all[0] ?? null;
  }, [versionsResource.data]);

  const goToInstance = (instanceId: string) => {
    navigate(hasAccount ? `/instances/${instanceId}?play=1` : `/instances/${instanceId}`);
  };

  const ensureVersion = (): string | null => {
    if (latest) return latest.id;
    push({
      tone: "error",
      title: "Не удалось получить список версий",
      description:
        versionsResource.error?.message ??
        "Проверьте подключение к интернету и нажмите «Повторить».",
    });
    return null;
  };

  const createVanilla = async () => {
    if (busy) return;
    const version = ensureVersion();
    if (!version) return;
    setBusy("vanilla");
    setStatusText(`Создаём сборку Minecraft ${version}…`);
    try {
      const created = await api.createInstance({
        name: `Minecraft ${version}`,
        minecraftVersion: version,
        loaderKind: "vanilla",
        loaderVersion: null,
      });
      push({
        tone: "success",
        title: "Сборка готова",
        description: `Minecraft ${version}. Java и файлы игры скачаются автоматически при запуске.`,
      });
      goToInstance(created.id);
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось создать сборку",
        description: toAppError(reason).message,
      });
    } finally {
      setBusy(null);
      setStatusText(null);
    }
  };

  const createFabric = async () => {
    if (busy) return;
    const version = ensureVersion();
    if (!version) return;
    setBusy("fabric");
    setStatusText("Подбираем версию Fabric…");
    const loaderTaskId = crypto.randomUUID();
    setTaskId(loaderTaskId);
    try {
      const loaders = await api.listLoaderVersions("fabric", version);
      const loader = loaders.versions.find((item) => item.stable) ?? loaders.versions[0];
      if (!loader) {
        push({
          tone: "error",
          title: "Для этой версии пока нет Fabric",
          description: `Попробуйте «Просто играть» — Minecraft ${version} без модов.`,
        });
        return;
      }
      setStatusText(`Создаём сборку Fabric ${loader.version} для Minecraft ${version}…`);
      const created = await api.createInstance({
        name: `Fabric ${version}`,
        minecraftVersion: version,
        loaderKind: "fabric",
        loaderVersion: loader.version,
        taskId: loaderTaskId,
      });
      const failedMods: string[] = [];
      if (optimize) {
        for (const mod of OPTIMIZATION_MODS) {
          setStatusText(`Устанавливаем ${mod.title}…`);
          const modTaskId = crypto.randomUUID();
          setTaskId(modTaskId);
          try {
            await api.catalogInstall(created.id, "modrinth", "mod", mod.id, null, modTaskId);
          } catch (reason) {
            failedMods.push(`${mod.title}: ${toAppError(reason).message}`);
          }
        }
      }
      if (failedMods.length > 0) {
        push({
          tone: "warning",
          title: "Сборка создана, но не все моды установились",
          description: failedMods.join(" · "),
        });
      } else {
        push({
          tone: "success",
          title: optimize ? "Сборка с модами готова" : "Сборка Fabric готова",
          description: `Minecraft ${version} · Fabric ${loader.version}${
            optimize ? " · Sodium, Iris, Lithium" : ""
          }.`,
        });
      }
      goToInstance(created.id);
    } catch (reason) {
      push({
        tone: "error",
        title: "Не удалось создать сборку с модами",
        description: toAppError(reason).message,
      });
    } finally {
      setBusy(null);
      setStatusText(null);
      setTaskId(null);
    }
  };

  return (
    <section aria-labelledby="quick-start-heading">
      <div className="mb-4">
        <h2 id="quick-start-heading" className="text-lg font-semibold tracking-tight text-frost-text">
          Быстрый старт
        </h2>
        <p className="mt-1 text-sm leading-relaxed text-frost-muted">
          Выберите, как хотите играть — остальное Frostborn настроит сам.
        </p>
      </div>

      <div className="grid gap-4 lg:grid-cols-3">
        <Card className="flex flex-col p-5 transition-[border-color,transform] duration-150 ease-out hover:-translate-y-px hover:border-sky-400/30">
          <span className="flex h-10 w-10 items-center justify-center rounded-xl border border-sky-400/20 bg-sky-400/10 text-sky-300">
            <Play className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
          </span>
          <h3 className="mt-4 text-base font-semibold tracking-tight text-frost-text">Просто играть</h3>
          <p className="mt-1.5 flex-1 text-sm leading-relaxed text-frost-muted">
            Чистая версия Minecraft без модов. Подойдёт, если хочется сразу в игру.
          </p>
          <div className="mt-3 flex flex-wrap items-center gap-2 text-xs text-frost-muted">
            <CheckCircle2 className="h-4 w-4 text-frost-success" strokeWidth={1.9} aria-hidden="true" />
            <span>
              {latest
                ? `Minecraft ${latest.id} · Java скачается сама`
                : versionsResource.loading
                  ? "Загружаем последнюю версию…"
                  : "Версия появится при подключении к сети"}
            </span>
          </div>
          <Button
            variant="primary"
            icon={Play}
            loading={busy === "vanilla"}
            disabled={busy !== null || !latest}
            className="mt-4 w-full"
            onClick={() => void createVanilla()}
          >
            Играть
          </Button>
        </Card>

        <Card className="flex flex-col border-sky-400/20 p-5 transition-[border-color,transform] duration-150 ease-out hover:-translate-y-px hover:border-sky-400/40">
          <span className="flex h-10 w-10 items-center justify-center rounded-xl border border-sky-400/20 bg-sky-400/10 text-sky-300">
            <Layers className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
          </span>
          <h3 className="mt-4 text-base font-semibold tracking-tight text-frost-text">
            Играть с модами
          </h3>
          <p className="mt-1.5 flex-1 text-sm leading-relaxed text-frost-muted">
            Fabric — рекомендуется для большинства модов и оптимизации.
          </p>
          <label className="mt-3 flex cursor-pointer items-start gap-2.5 rounded-xl border border-slate-800/80 bg-frost-bg/35 px-3 py-2.5">
            <input
              type="checkbox"
              checked={optimize}
              disabled={busy !== null}
              onChange={(event) => setOptimize(event.target.checked)}
              className="mt-0.5 h-4 w-4 shrink-0 accent-sky-400"
            />
            <span className="min-w-0">
              <span className="flex items-center gap-1.5 text-xs font-medium text-frost-text">
                <Sparkles className="h-3.5 w-3.5 text-sky-300" strokeWidth={1.9} aria-hidden="true" />
                Оптимизация в 1 клик
              </span>
              <span className="mt-0.5 block text-xs leading-relaxed text-frost-muted">
                Sodium + Iris + Lithium — выше FPS и поддержка шейдеров
              </span>
            </span>
          </label>
          <Button
            variant="primary"
            icon={Wand2}
            loading={busy === "fabric"}
            disabled={busy !== null || !latest}
            className="mt-4 w-full"
            onClick={() => void createFabric()}
          >
            {optimize ? "Собрать с оптимизацией" : "Собрать с модами"}
          </Button>
        </Card>

        <Card className="flex flex-col p-5 transition-[border-color,transform] duration-150 ease-out hover:-translate-y-px hover:border-sky-400/30">
          <span className="flex h-10 w-10 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-sky-300">
            <FileArchive className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
          </span>
          <h3 className="mt-4 text-base font-semibold tracking-tight text-frost-text">
            Готовый модпак
          </h3>
          <p className="mt-1.5 flex-1 text-sm leading-relaxed text-frost-muted">
            Готовые наборы модов и оптимизаций из каталога — установятся в новую сборку сами.
          </p>
          <div className="mt-3 text-xs text-frost-muted">
            Загрузчик и файлы установятся автоматически
          </div>
          <Button
            variant="secondary"
            icon={FileArchive}
            disabled={busy !== null}
            className="mt-4 w-full"
            onClick={() => navigate("/catalog?tab=modpacks")}
          >
            Открыть модпаки
          </Button>
        </Card>
      </div>

      {busy ? (
        <div className="mt-4 space-y-3">
          {progress ? (
            <TaskProgressView task={progress} />
          ) : (
            <div className="flex items-center gap-2 rounded-xl border border-slate-800/80 bg-frost-bg/40 px-4 py-3 text-sm text-frost-muted">
              <Loader2 className="h-4 w-4 animate-spin text-sky-300" aria-hidden="true" />
              {statusText ?? "Готовим сборку…"}
            </div>
          )}
        </div>
      ) : null}

      <div className="mt-5 flex flex-wrap items-center gap-x-4 gap-y-2 px-1 text-xs text-frost-muted">
        <span>Хотите настроить всё сами?</span>
        <button
          type="button"
          onClick={onCreateManual}
          className="rounded-md font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
        >
          Создать сборку вручную
        </button>
      </div>
    </section>
  );
}
