import { useState, type ReactNode } from "react";
import { Link } from "react-router-dom";
import {
  AlertCircle,
  Bookmark,
  CheckCircle2,
  Clock3,
  FolderOpen,
  Info,
  ShieldCheck,
  UserRound,
  Zap,
  type LucideIcon,
} from "lucide-react";

import { Button } from "../../../components/ui/Button";
import { Card, CardHeader } from "../../../components/ui/Card";
import { Badge } from "../../../components/ui/Feedback";
import { TaskProgressView } from "../../../components/ui/TaskProgressView";
import { useToast } from "../../../components/ui/Toast";
import { useTaskProgress } from "../../../context/TaskProgressContext";
import { useDataChanged } from "../../../hooks/useDataChanged";
import { useResource } from "../../../hooks/useResource";
import { useShellActions } from "../../../hooks/useShellActions";
import {
  accountTypeLabel,
  cn,
  formatDate,
  formatPlaytime,
  loaderLabel,
  monogram,
  sourceLabel,
} from "../../../lib/format";
import { api, findLaunchAccount, toAppError } from "../../../lib/ipc";
import type { AccountsView, HabitsSnapshot, InstanceDetail } from "../../../lib/types";
import { CaptureHabitsModal } from "../CaptureHabitsModal";

export interface OverviewTabProps {
  instance: InstanceDetail;
  accounts: AccountsView | null;
}

export function OverviewTab({ instance, accounts }: OverviewTabProps) {
  const { openFolderSafe } = useShellActions();
  const { push } = useToast();
  const { tasks } = useTaskProgress();
  const dto = instance;
  // Аккаунт, с которым сборка реально запустится (lastAccountId → глобальный активный).
  const activeAccount = findLaunchAccount(accounts, dto.lastAccountId);
  const [verifyTaskId, setVerifyTaskId] = useState<string | null>(null);
  const [verifying, setVerifying] = useState(false);
  const verifyProgress = verifyTaskId ? tasks[verifyTaskId] : undefined;
  const [habitsOpen, setHabitsOpen] = useState(false);
  const habitsResource = useResource<HabitsSnapshot | null>(() => api.getHabits(), []);
  useDataChanged(["habits"], habitsResource.reload);
  const habitsSnapshot = habitsResource.data;
  const lastSession = dto.lastSession;
  const lastCrashCategory =
    lastSession && lastSession.exitCode !== null && lastSession.exitCode !== 0 && !lastSession.stoppedByUser
      ? lastSession.crashCategory
      : null;
  const loaderText =
    dto.loader.kind === "vanilla"
      ? ""
      : ` ${dto.loader.version ?? ""}`.trimEnd();

  const cancelVerify = async () => {
    if (!verifyTaskId) return;
    await api.cancelTask(verifyTaskId).catch(() => undefined);
  };

  const handleVerifyFiles = async () => {
    if (verifying || instance.running) return;
    const taskId = crypto.randomUUID();
    setVerifyTaskId(taskId);
    setVerifying(true);
    try {
      const report = await api.verifyInstanceFiles(instance.id, true, taskId);
      push({
        tone: "success",
        title: report.repaired > 0 ? "Файлы проверены и восстановлены" : "Все файлы в порядке",
        description: `Проверено: ${report.checked} · восстановлено: ${report.repaired}.`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      if (error.code === "TASK_CANCELLED") {
        push({ tone: "info", title: "Проверка файлов отменена" });
      } else {
        push({
          tone: "error",
          title: "Не удалось проверить файлы",
          description: error.message,
        });
      }
    } finally {
      setVerifying(false);
      setVerifyTaskId(null);
    }
  };

  return (
    <>
    <div className="grid gap-5 xl:grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)]">
      <div className="space-y-5">
        <Card className="p-5">
          <CardHeader
            icon={CheckCircle2}
            title="Готовность сборки"
            description="Что уже готово к запуску."
          />
          <div className="mt-4">
            {activeAccount ? (
              <ReadinessRow
                tone="success"
                icon={CheckCircle2}
                title="Аккаунт готов"
                description={`${activeAccount.username} · ${accountTypeLabel(activeAccount.type)}`}
                action={
                  <Link
                    to="/accounts"
                    className="rounded-md text-xs font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  >
                    Сменить
                  </Link>
                }
              />
            ) : (
              <ReadinessRow
                tone="warning"
                icon={AlertCircle}
                title="Аккаунт не выбран"
                description="Добавьте оффлайн-аккаунт, чтобы подготовить сборку к запуску."
                action={
                  <Link
                    to="/accounts"
                    className="rounded-md text-xs font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  >
                    К аккаунтам
                  </Link>
                }
              />
            )}
            <ReadinessRow
              tone="neutral"
              icon={Clock3}
              title="Java"
              description={
                dto.java.mode === "manual" && dto.java.executable
                  ? "Используется выбранная Java."
                  : "Java подберётся автоматически при запуске."
              }
              action={
                <Link
                  to={`/instances/${instance.id}?tab=launch`}
                  className="rounded-md text-xs font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                >
                  Настроить
                </Link>
              }
            />
            <ReadinessRow
              tone="neutral"
              icon={ShieldCheck}
              title="Файлы Minecraft"
              description="Файлы игры проверяются и восстанавливаются автоматически."
            />
            {lastCrashCategory ? (
              <ReadinessRow
                tone="warning"
                icon={AlertCircle}
                title="Последний запуск завершился с ошибкой"
                description="Откройте «Консоль»: разбор ошибки показан сверху, с кнопкой исправления."
                action={
                  <Link
                    to={`/instances/${instance.id}?tab=console`}
                    className="rounded-md text-xs font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
                  >
                    Консоль
                  </Link>
                }
              />
            ) : null}
            {dto.loader.kind === "vanilla" ? (
              <ReadinessRow
                tone="success"
                icon={CheckCircle2}
                title="Vanilla"
                description="Чистая версия Minecraft без модов."
              />
            ) : dto.loader.resolvedVersionId ? (
              <ReadinessRow
                tone="success"
                icon={CheckCircle2}
                title={`${loaderLabel(dto.loader.kind)}${loaderText}`}
                description="Загрузчик установлен и готов к запуску."
              />
            ) : (
              <ReadinessRow
                tone="neutral"
                icon={Clock3}
                title={`${loaderLabel(dto.loader.kind)}${loaderText}`}
                description="Загрузчик установится автоматически при первом запуске."
              />
            )}
          </div>
        </Card>

        <Card className="p-5">
          <CardHeader
            icon={Zap}
            title="Быстрые действия"
            description="Частые действия."
          />
          <div className="mt-4 space-y-1">
            <ActionRow
              title="Открыть папку сборки"
              description="Папка .minecraft с модами, мирами и настройками."
              action={
                <Button
                  variant="secondary"
                  size="sm"
                  icon={FolderOpen}
                  onClick={() => openFolderSafe(instance.paths.gameDir, "папку сборки")}
                >
                  Открыть
                </Button>
              }
            />
            <ActionRow
              title="Проверить и починить файлы"
              description="Проверить файлы игры и восстановить повреждённые."
              action={
                <Button
                  variant="secondary"
                  size="sm"
                  icon={ShieldCheck}
                  loading={verifying}
                  disabled={instance.running}
                  title={
                    instance.running
                      ? "Остановите игру, чтобы проверить и починить файлы"
                      : "Проверить файлы игры и восстановить повреждённые"
                  }
                  onClick={handleVerifyFiles}
                >
                  Проверить и починить
                </Button>
              }
            />
            <ActionRow
              title="Сохранить в «Мои привычки»"
              description={
                habitsSnapshot
                  ? `Сохранено ${formatDate(habitsSnapshot.capturedAt)} · сборка «${habitsSnapshot.sourceInstanceName}» · ресурспаков: ${habitsSnapshot.resourcepackCount}. Новое сохранение заменит прошлое.`
                  : "Сохранить настройки игры, серверы и ресурспаки, чтобы новые сборки сразу были с ними."
              }
              action={
                <Button
                  variant="secondary"
                  size="sm"
                  icon={Bookmark}
                  disabled={instance.running}
                  title={
                    instance.running
                      ? "Остановите игру, чтобы сохранить привычки"
                      : "Сохранить настройки, серверы и ресурспаки в «Мои привычки»"
                  }
                  onClick={() => setHabitsOpen(true)}
                >
                  {habitsSnapshot ? "Обновить" : "Сохранить"}
                </Button>
              }
            />
            {verifyProgress && verifying ? (
              <TaskProgressView task={verifyProgress} className="mt-3" onCancel={cancelVerify} />
            ) : null}
          </div>
        </Card>
      </div>

      <div className="space-y-5">
        <Card className="p-5">
          <CardHeader
            icon={UserRound}
            title="Аккаунт"
            action={
              <Link
                to="/accounts"
                className="rounded-md text-xs font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
              >
                Управлять
              </Link>
            }
          />
          {activeAccount ? (
            <div className="mt-4 flex items-center gap-3">
              <div
                className="flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl border border-slate-800/80 bg-frost-bg/50 text-base font-semibold text-sky-300"
                aria-hidden="true"
              >
                {monogram(activeAccount.username)}
              </div>
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="truncate text-sm font-semibold text-frost-text">
                    {activeAccount.username}
                  </span>
                  <Badge tone={activeAccount.type === "offline" ? "neutral" : "accent"}>
                    {accountTypeLabel(activeAccount.type)}
                  </Badge>
                </div>
              </div>
            </div>
          ) : (
            <div className="mt-4 rounded-xl border border-dashed border-slate-800/80 bg-frost-bg/25 px-4 py-4 text-sm text-frost-muted">
              Аккаунт не выбран.{" "}
              <Link
                to="/accounts"
                className="font-medium text-frost-accent transition-colors hover:text-frost-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-sky-300/70"
              >
                Добавить аккаунт
              </Link>
            </div>
          )}
        </Card>

        <Card className="p-5">
          <CardHeader icon={Info} title="О сборке" description="Параметры сборки и папка файлов." />
          <dl className="mt-4 divide-y divide-slate-800/60 text-sm">
            <InfoRow label="Версия Minecraft" value={dto.minecraftVersion} mono />
            <InfoRow
              label="Загрузчик"
              value={`${loaderLabel(dto.loader.kind)}${loaderText}`}
            />
            <InfoRow label="Источник" value={sourceLabel(dto.source.kind)} />
            <InfoRow label="Создана" value={formatDate(dto.createdAt)} />
            <InfoRow label="Обновлена" value={formatDate(dto.updatedAt)} />
            <InfoRow
              label="Время в игре"
              value={dto.playtimeSeconds > 0 ? formatPlaytime(dto.playtimeSeconds) : "0 мин"}
            />
            <div className="pt-3">
              <dt className="text-xs font-medium text-frost-muted">Папка .minecraft</dt>
              <dd
                className="mt-1 break-all font-mono text-xs leading-relaxed text-frost-muted"
                title={instance.paths.gameDir}
              >
                {instance.paths.gameDir}
              </dd>
            </div>
          </dl>
        </Card>
      </div>
    </div>

    <CaptureHabitsModal
      open={habitsOpen}
      instanceId={instance.id}
      instanceName={instance.name}
      onClose={() => setHabitsOpen(false)}
      onSaved={(snapshot) => {
        habitsResource.setData(snapshot);
        setHabitsOpen(false);
        push({
          tone: "success",
          title: "«Мои привычки» сохранены",
          description: `Источник: «${snapshot.sourceInstanceName}» · ресурспаков: ${snapshot.resourcepackCount}.`,
        });
      }}
    />
    </>
  );
}

interface ReadinessRowProps {
  tone: "success" | "warning" | "neutral";
  icon: LucideIcon;
  title: string;
  description: string;
  action?: ReactNode;
}

function ReadinessRow({ tone, icon: Icon, title, description, action }: ReadinessRowProps) {
  return (
    <div className="flex items-start gap-3 border-t border-slate-800/60 py-4 first:border-t-0 first:pt-0 last:pb-0">
      <span
        className={cn(
          "mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border",
          tone === "success" && "border-frost-success/25 bg-frost-success/10 text-frost-success",
          tone === "warning" && "border-frost-warning/25 bg-frost-warning/10 text-frost-warning",
          tone === "neutral" && "border-slate-800/80 bg-frost-bg/40 text-frost-muted",
        )}
      >
        <Icon className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
      </span>
      <div className="min-w-0 flex-1">
        <div className="text-sm font-medium text-frost-text">{title}</div>
        <p className="mt-0.5 text-xs leading-relaxed text-frost-muted">{description}</p>
      </div>
      {action ? <div className="shrink-0 pt-0.5">{action}</div> : null}
    </div>
  );
}

interface ActionRowProps {
  title: string;
  description: string;
  action: ReactNode;
}

function ActionRow({ title, description, action }: ActionRowProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-800/60 py-4 first:border-t-0 first:pt-0 last:pb-0">
      <div className="min-w-0 flex-1 basis-52">
        <div className="text-sm font-medium text-frost-text">{title}</div>
        <p className="mt-0.5 text-xs leading-relaxed text-frost-muted">{description}</p>
      </div>
      <div className="shrink-0">{action}</div>
    </div>
  );
}

function InfoRow({ label, value, mono = false }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-start justify-between gap-4 py-3 first:pt-0">
      <dt className="shrink-0 text-xs text-frost-muted">{label}</dt>
      <dd
        className={cn(
          "min-w-0 break-all text-right text-sm text-frost-text",
          mono && "font-mono text-xs text-frost-text",
        )}
      >
        {value}
      </dd>
    </div>
  );
}
