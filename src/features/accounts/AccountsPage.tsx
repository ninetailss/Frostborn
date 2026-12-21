import { useState, type ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import {
  Check,
  Globe2,
  KeyRound,
  RefreshCw,
  Settings2,
  Trash2,
  UserPlus,
  UserRound,
  type LucideIcon,
} from "lucide-react";

import { PageHeader } from "../../components/layout/PageHeader";
import { Button } from "../../components/ui/Button";
import { Card } from "../../components/ui/Card";
import { ConfirmDialog } from "../../components/ui/ConfirmDialog";
import { Badge, EmptyState, ErrorState, Skeleton } from "../../components/ui/Feedback";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/Table";
import { useToast } from "../../components/ui/Toast";
import { useDataChanged } from "../../hooks/useDataChanged";
import { useResource } from "../../hooks/useResource";
import {
  accountTypeLabel,
  cn,
  formatDate,
  monogram,
  pluralize,
} from "../../lib/format";
import { api, findActiveAccount, toAppError } from "../../lib/ipc";
import { openExternal } from "../../lib/links";
import type { AccountSummary, AccountsView, ElybyFlow, MicrosoftFlow } from "../../lib/types";
import { AddOfflineModal } from "./AddOfflineModal";
import { ElybyLoginModal } from "./ElybyLoginModal";
import { MicrosoftLoginModal } from "./MicrosoftLoginModal";

export function AccountsPage() {
  const { push } = useToast();
  const navigate = useNavigate();
  const resource = useResource<AccountsView>(() => api.listAccounts(), []);
  const configResource = useResource(() => api.getConfig(), []);
  useDataChanged(["accounts"], resource.reload);
  useDataChanged(["config"], configResource.reload);

  const [offlineOpen, setOfflineOpen] = useState(false);
  const [activeBusyId, setActiveBusyId] = useState<string | null>(null);
  const [removeTarget, setRemoveTarget] = useState<AccountSummary | null>(null);
  const [removing, setRemoving] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const [msFlow, setMsFlow] = useState<MicrosoftFlow | null>(null);
  const [elyFlow, setElyFlow] = useState<ElybyFlow | null>(null);
  const [providerBusy, setProviderBusy] = useState<"microsoft" | "elyby" | null>(null);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);

  const accounts = resource.data?.accounts ?? [];
  const activeAccount = findActiveAccount(resource.data);
  const config = configResource.data;
  const configUnknown = config === null;
  const configChecking = configUnknown && configResource.loading;
  const microsoftNeedsSetup =
    config !== null && config.microsoftClientId.trim().length === 0;
  const elybyNeedsSetup =
    config !== null &&
    (config.elybyClientId.trim().length === 0 || !config.elybyClientSecretSet);

  const handleMakeActive = async (account: AccountSummary) => {
    if (account.active || activeBusyId || removing) return;
    setActiveBusyId(account.id);
    try {
      const view = await api.setActiveAccount(account.id);
      resource.setData(view);
      push({
        tone: "success",
        title: "Активный аккаунт изменён",
        description: `При запуске игр будет использоваться «${account.username}».`,
      });
    } catch (reason) {
      const error = toAppError(reason);
      push({ tone: "error", title: "Не удалось выбрать аккаунт", description: error.message });
    } finally {
      setActiveBusyId(null);
    }
  };

  const openRemove = (account: AccountSummary) => {
    setRemoveTarget(account);
    setRemoveError(null);
  };

  const closeRemove = () => {
    if (removing) return;
    setRemoveTarget(null);
    setRemoveError(null);
  };

  const handleRemove = async () => {
    if (!removeTarget) return;
    setRemoving(true);
    setRemoveError(null);
    try {
      const view = await api.removeAccount(removeTarget.id);
      resource.setData(view);
      push({
        tone: "success",
        title: "Аккаунт удалён",
        description: `«${removeTarget.username}» больше не хранится в Frostborn.`,
      });
      setRemoveTarget(null);
    } catch (reason) {
      const error = toAppError(reason);
      setRemoveError(error.message);
      push({ tone: "error", title: "Не удалось удалить аккаунт", description: error.message });
    } finally {
      setRemoving(false);
    }
  };

  const handleOfflineAdded = (view: AccountsView) => {
    resource.setData(view);
    setOfflineOpen(false);
    push({
      tone: "success",
      title: "Оффлайн-аккаунт добавлен",
      description: "Он выбран активным.",
    });
  };

  const toastAuthError = (title: string, reason: unknown) => {
    const error = toAppError(reason);
    push({
      tone: "error",
      title,
      description: error.details ? `${error.message} (${error.details})` : error.message,
    });
  };

  const startMicrosoftLogin = async () => {
    if (providerBusy) return;
    setProviderBusy("microsoft");
    try {
      const flow = await api.beginMicrosoftLogin();
      setMsFlow(flow);
    } catch (reason) {
      toastAuthError("Не удалось начать вход через Microsoft", reason);
    } finally {
      setProviderBusy(null);
    }
  };

  const startElybyLogin = async () => {
    if (providerBusy) return;
    setProviderBusy("elyby");
    try {
      const flow = await api.beginElybyLogin();
      try {
        await openExternal(flow.authUrl);
      } catch (browserError) {
        await api.cancelElybyLogin(flow.flowId).catch(() => undefined);
        toastAuthError("Не удалось открыть браузер для входа Ely.by", browserError);
        return;
      }
      setElyFlow(flow);
    } catch (reason) {
      toastAuthError("Не удалось начать вход через Ely.by", reason);
    } finally {
      setProviderBusy(null);
    }
  };

  const restartElybyLogin = async () => {
    if (elyFlow) {
      await api.cancelElybyLogin(elyFlow.flowId).catch(() => undefined);
      setElyFlow(null);
    }
    if (!providerBusy) {
      await startElybyLogin();
    }
  };

  const handleLoginComplete = (view: AccountsView, provider: "Microsoft" | "Ely.by") => {
    resource.setData(view);
    setMsFlow(null);
    setElyFlow(null);
    const active = findActiveAccount(view);
    push({
      tone: "success",
      title: `Вход через ${provider} выполнен`,
      description: active
        ? `Аккаунт «${active.username}» выбран активным.`
        : "Аккаунт сохранён.",
    });
  };

  const handleRefresh = async (account: AccountSummary) => {
    if (refreshingId) return;
    setRefreshingId(account.id);
    try {
      const view = await api.refreshAccount(account.id);
      resource.setData(view);
      const refreshed = view.accounts.find((item) => item.id === account.id);
      push({
        tone: "success",
        title: "Профиль обновлён",
        description: refreshed
          ? `${refreshed.username} · ${accountTypeLabel(refreshed.type)} · профиль обновлён.`
          : `Аккаунт «${account.username}» обновлён.`,
      });
    } catch (reason) {
      toastAuthError("Не удалось обновить профиль", reason);
    } finally {
      setRefreshingId(null);
    }
  };

  const initialLoading = resource.loading && !resource.data;

  return (
    <div>
      <PageHeader
        title="Аккаунты"
        description="Выберите аккаунт для запуска игр или добавьте новый."
      />

      {resource.error && resource.data ? (
        <ErrorState
          error={resource.error}
          onRetry={resource.reload}
          title="Не удалось обновить список аккаунтов"
          className="mb-5"
        />
      ) : null}

      {resource.error && !resource.data ? (
        <ErrorState error={resource.error} onRetry={resource.reload} />
      ) : initialLoading ? (
        <AccountsSkeleton />
      ) : (
        <div className="space-y-5">
          {activeAccount ? (
            <ActiveAccountCard
              account={activeAccount}
              onRefresh={
                activeAccount.type === "offline" ? undefined : () => void handleRefresh(activeAccount)
              }
              refreshing={refreshingId === activeAccount.id}
              onRelogin={
                activeAccount.type === "offline"
                  ? undefined
                  : activeAccount.type === "microsoft"
                    ? () => void startMicrosoftLogin()
                    : () => void startElybyLogin()
              }
              reloginBusy={providerBusy !== null}
            />
          ) : null}

          {accounts.length > 0 ? (
            <Card className="overflow-hidden">
              <div className="flex items-center justify-between gap-3 border-b border-slate-800/70 px-5 py-4">
                <div>
                  <h2 className="text-base font-semibold leading-6 tracking-tight text-frost-text">
                    Сохранённые аккаунты
                  </h2>
                  <p className="mt-0.5 text-sm text-frost-muted">
                    {accounts.length} {pluralize(accounts.length, ["аккаунт", "аккаунта", "аккаунтов"])}
                  </p>
                </div>
                <Button variant="secondary" size="sm" icon={UserPlus} onClick={() => setOfflineOpen(true)}>
                  Добавить
                </Button>
              </div>
              <Table className="min-w-[860px]">
                <TableHeader>
                  <tr>
                    <TableHead className="px-5 py-3">Аккаунт</TableHead>
                    <TableHead className="px-5 py-3">Тип</TableHead>
                    <TableHead className="px-5 py-3">Статус</TableHead>
                    <TableHead className="px-5 py-3">Последний вход</TableHead>
                    <TableHead className="px-5 py-3 text-right">Действия</TableHead>
                  </tr>
                </TableHeader>
                <TableBody>
                  {accounts.map((account) => (
                    <TableRow key={account.id}>
                      <TableCell className="px-5 py-4">
                        <div className="flex items-center gap-3">
                          <div
                            className={cn(
                              "flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border text-sm font-semibold",
                              account.active
                                ? "border-sky-400/25 bg-sky-400/10 text-sky-300"
                                : "border-slate-800/80 bg-frost-bg/50 text-frost-muted",
                            )}
                            aria-hidden="true"
                          >
                            {monogram(account.username)}
                          </div>
                          <div className="min-w-0">
                            <div className="truncate text-sm font-medium text-frost-text">
                              {account.username}
                            </div>
                            <div className="mt-0.5 truncate text-xs text-frost-muted">
                              Добавлен {formatDate(account.createdAt)}
                            </div>
                          </div>
                        </div>
                      </TableCell>
                      <TableCell className="px-5 py-4">
                        <Badge tone={account.type === "offline" ? "neutral" : "accent"}>
                          {accountTypeLabel(account.type)}
                        </Badge>
                      </TableCell>
                      <TableCell className="px-5 py-4">
                        <div className="flex flex-wrap items-center gap-2">
                          {account.active ? (
                            <Badge tone="success" icon={Check}>
                              Активный
                            </Badge>
                          ) : (
                            <Button
                              variant="secondary"
                              size="sm"
                              loading={activeBusyId === account.id}
                              disabled={activeBusyId !== null || removing}
                              onClick={() => handleMakeActive(account)}
                            >
                              Выбрать
                            </Button>
                          )}
                          {account.needsReauth ? <Badge tone="warning">Войти заново</Badge> : null}
                        </div>
                      </TableCell>
                      <TableCell className="px-5 py-4 text-xs text-frost-muted">
                        {account.lastUsedAt ? formatDate(account.lastUsedAt) : "Ещё не использовался"}
                      </TableCell>
                      <TableCell className="px-5 py-4">
                        <div className="flex items-center justify-end gap-1.5">
                          {account.needsReauth && account.type !== "offline" ? (
                            <Button
                              variant="secondary"
                              size="sm"
                              icon={RefreshCw}
                              loading={
                                providerBusy === (account.type === "microsoft" ? "microsoft" : "elyby")
                              }
                              disabled={providerBusy !== null}
                              onClick={() =>
                                account.type === "microsoft"
                                  ? void startMicrosoftLogin()
                                  : void startElybyLogin()
                              }
                            >
                              Войти заново
                            </Button>
                          ) : account.type !== "offline" ? (
                            <Button
                              variant="ghost"
                              size="iconSm"
                              aria-label={`Обновить профиль ${account.username}`}
                              title="Обновить профиль"
                              loading={refreshingId === account.id}
                              disabled={refreshingId !== null}
                              onClick={() => void handleRefresh(account)}
                            >
                              <RefreshCw className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                            </Button>
                          ) : null}
                          <Button
                            variant="dangerGhost"
                            size="iconSm"
                            aria-label={`Удалить аккаунт ${account.username}`}
                            title="Удалить аккаунт"
                            disabled={removing}
                            onClick={() => openRemove(account)}
                          >
                            <Trash2 className="h-4 w-4" strokeWidth={1.9} aria-hidden="true" />
                          </Button>
                        </div>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </Card>
          ) : (
            <EmptyState
              compact
              icon={UserRound}
              title="Аккаунтов пока нет"
              description="Добавьте локальный оффлайн-профиль с ником — это два клика. Вход через Microsoft и Ely.by появится, когда будет подключён."
            />
          )}

          <section aria-labelledby="add-account-heading">
            <div className="mb-3">
              <h2
                id="add-account-heading"
                className="text-base font-semibold leading-6 tracking-tight text-frost-text"
              >
                Добавить аккаунт
              </h2>
              <p className="mt-1 text-sm leading-relaxed text-frost-muted">
                Создайте локальный профиль с ником или войдите через подключённый сервис.
              </p>
            </div>

            <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(280px,1fr))]">
              <ProviderCard
                icon={KeyRound}
                title="Microsoft"
                description={
                  configUnknown
                    ? configChecking
                      ? "Проверяем доступность входа…"
                      : "Не удалось проверить доступность входа. Попробуйте ещё раз."
                    : microsoftNeedsSetup
                      ? "Вход через Microsoft пока недоступен в этой сборке. Играйте через оффлайн-профиль — он работает сразу."
                      : "Вход через аккаунт Microsoft. Работает на официальных серверах Minecraft."
                }
                badge={
                  configUnknown ? (
                    <Badge tone="neutral">{configChecking ? "Проверка…" : "Нет данных"}</Badge>
                  ) : microsoftNeedsSetup ? (
                    <Badge tone="neutral">Пока недоступно</Badge>
                  ) : (
                    <Badge tone="success">Готово к входу</Badge>
                  )
                }
                buttonLabel={
                  configUnknown ? "Повторить" : microsoftNeedsSetup ? "Как включить" : "Войти"
                }
                buttonIcon={
                  configUnknown ? RefreshCw : microsoftNeedsSetup ? Settings2 : undefined
                }
                buttonAriaLabel={
                  configUnknown
                    ? "Повторить проверку доступности входа Microsoft"
                    : microsoftNeedsSetup
                      ? "Как включить вход через Microsoft"
                      : "Войти через Microsoft"
                }
                loading={providerBusy === "microsoft"}
                disabled={providerBusy !== null || configChecking}
                buttonTitle={
                  configUnknown
                    ? "Повторить проверку"
                    : microsoftNeedsSetup
                      ? "Настройка входа для разработчиков"
                      : "Войти через Microsoft"
                }
                onClick={
                  configUnknown
                    ? configResource.reload
                    : microsoftNeedsSetup
                      ? () => navigate("/settings?dev=1")
                      : () => void startMicrosoftLogin()
                }
              />
              <ProviderCard
                icon={Globe2}
                title="Ely.by"
                description={
                  configUnknown
                    ? configChecking
                      ? "Проверяем доступность входа…"
                      : "Не удалось проверить доступность входа. Попробуйте ещё раз."
                    : elybyNeedsSetup
                      ? "Вход через Ely.by пока недоступен в этой сборке. Используйте оффлайн-профиль."
                      : "Вход через аккаунт Ely.by в браузере."
                }
                badge={
                  configUnknown ? (
                    <Badge tone="neutral">{configChecking ? "Проверка…" : "Нет данных"}</Badge>
                  ) : elybyNeedsSetup ? (
                    <Badge tone="neutral">Пока недоступно</Badge>
                  ) : (
                    <Badge tone="success">Готово к входу</Badge>
                  )
                }
                buttonLabel={
                  configUnknown ? "Повторить" : elybyNeedsSetup ? "Как включить" : "Войти"
                }
                buttonIcon={configUnknown ? RefreshCw : elybyNeedsSetup ? Settings2 : undefined}
                buttonAriaLabel={
                  configUnknown
                    ? "Повторить проверку доступности входа Ely.by"
                    : elybyNeedsSetup
                      ? "Как включить вход через Ely.by"
                      : "Войти через Ely.by"
                }
                loading={providerBusy === "elyby"}
                disabled={providerBusy !== null || configChecking}
                buttonTitle={
                  configUnknown
                    ? "Повторить проверку"
                    : elybyNeedsSetup
                      ? "Настройка входа для разработчиков"
                      : "Войти через Ely.by"
                }
                onClick={
                  configUnknown
                    ? configResource.reload
                    : elybyNeedsSetup
                      ? () => navigate("/settings?dev=1")
                      : () => void startElybyLogin()
                }
              />
              <ProviderCard
                icon={UserRound}
                title="Оффлайн"
                description="Локальный профиль с любым ником — для одиночной игры и локальных серверов."
                badge={<Badge tone="neutral">Без сети</Badge>}
                buttonLabel="Добавить аккаунт"
                buttonIcon={UserPlus}
                highlight
                onClick={() => setOfflineOpen(true)}
                buttonTitle="Добавить оффлайн-аккаунт"
              />
            </div>
          </section>
        </div>
      )}

      <AddOfflineModal
        open={offlineOpen}
        onClose={() => setOfflineOpen(false)}
        onAdded={handleOfflineAdded}
      />

      <MicrosoftLoginModal
        flow={msFlow}
        onClose={() => setMsFlow(null)}
        onComplete={(view) => handleLoginComplete(view, "Microsoft")}
      />
      <ElybyLoginModal
        flow={elyFlow}
        onClose={() => setElyFlow(null)}
        onComplete={(view) => handleLoginComplete(view, "Ely.by")}
        onRetry={() => void restartElybyLogin()}
      />

      <ConfirmDialog
        open={Boolean(removeTarget)}
        title="Удалить аккаунт?"
        description={
          removeTarget ? (
            <>
              Аккаунт «<span className="font-medium text-frost-text">{removeTarget.username}</span>» (
              {accountTypeLabel(removeTarget.type)}) будет удалён с этого компьютера.
            </>
          ) : undefined
        }
        confirmLabel="Удалить аккаунт"
        tone="danger"
        loading={removing}
        onConfirm={handleRemove}
        onClose={closeRemove}
      >
        {removeError ? (
          <div
            role="alert"
            className="rounded-xl border border-frost-danger/25 bg-frost-danger/[0.06] px-4 py-3 text-sm leading-relaxed text-frost-danger"
          >
            {removeError}
          </div>
        ) : null}
      </ConfirmDialog>
    </div>
  );
}

interface ActiveAccountCardProps {
  account: AccountSummary;
  onRefresh?: () => void;
  refreshing: boolean;
  onRelogin?: () => void;
  reloginBusy: boolean;
}

function ActiveAccountCard({
  account,
  onRefresh,
  refreshing,
  onRelogin,
  reloginBusy,
}: ActiveAccountCardProps) {
  return (
    <Card className="border-sky-400/20 p-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div className="flex min-w-0 items-center gap-4">
          <div
            className="flex h-14 w-14 shrink-0 items-center justify-center rounded-xl border border-sky-400/25 bg-sky-400/10 text-xl font-semibold text-sky-300"
            aria-hidden="true"
          >
            {monogram(account.username)}
          </div>
          <div className="min-w-0">
            <div className="text-xs font-medium text-frost-muted">
              Активный аккаунт
            </div>
            <div
              className="mt-1 flex flex-wrap items-center gap-2"
            >
              <h2 className="truncate text-xl font-semibold tracking-tight text-frost-text">
                {account.username}
              </h2>
              <Badge tone={account.type === "offline" ? "neutral" : "accent"}>
                {accountTypeLabel(account.type)}
              </Badge>
              {account.needsReauth ? <Badge tone="warning">Требуется войти заново</Badge> : null}
            </div>
          </div>
        </div>
        <div className="flex flex-col items-end gap-2 text-right text-xs leading-relaxed text-frost-muted">
          <div>
            <div>Создан: {formatDate(account.createdAt)}</div>
            <div>
              Последний вход: {account.lastUsedAt ? formatDate(account.lastUsedAt) : "ещё не было"}
            </div>
          </div>
          {account.type !== "offline" ? (
            <div className="flex flex-wrap justify-end gap-2">
              {onRefresh ? (
                <Button
                  variant="secondary"
                  size="sm"
                  icon={RefreshCw}
                  loading={refreshing}
                  disabled={refreshing || reloginBusy}
                  onClick={onRefresh}
                >
                  Обновить профиль
                </Button>
              ) : null}
              {account.needsReauth && onRelogin ? (
                <Button
                  variant="primary"
                  size="sm"
                  icon={RefreshCw}
                  loading={reloginBusy}
                  disabled={reloginBusy}
                  onClick={onRelogin}
                >
                  Войти заново
                </Button>
              ) : null}
            </div>
          ) : null}
        </div>
      </div>
    </Card>
  );
}

interface ProviderCardProps {
  icon: LucideIcon;
  title: string;
  description: string;
  badge: ReactNode;
  buttonLabel: string;
  buttonIcon?: LucideIcon;
  buttonAriaLabel?: string;
  loading?: boolean;
  disabled?: boolean;
  highlight?: boolean;
  buttonTitle?: string;
  onClick?: () => void;
}

function ProviderCard({
  icon: Icon,
  title,
  description,
  badge,
  buttonLabel,
  buttonIcon,
  buttonAriaLabel,
  loading = false,
  disabled = false,
  highlight = false,
  buttonTitle,
  onClick,
}: ProviderCardProps) {
  return (
    <Card
      className={cn(
        "flex flex-col p-5 transition-colors duration-150",
        highlight && "border-sky-400/25 hover:border-sky-400/40",
      )}
    >
      <div className="flex items-start justify-between gap-3">
        <span className="flex h-10 w-10 items-center justify-center rounded-xl border border-slate-800/80 bg-frost-bg/50 text-sky-300">
          <Icon className="h-[18px] w-[18px]" strokeWidth={1.9} aria-hidden="true" />
        </span>
        {badge}
      </div>
      <h3 className="mt-4 text-base font-semibold tracking-tight text-frost-text">{title}</h3>
      <p className="mt-2 flex-1 text-sm leading-relaxed text-frost-muted">{description}</p>
      <Button
        variant={disabled && !loading ? "secondary" : highlight ? "primary" : "secondary"}
        icon={buttonIcon}
        loading={loading}
        disabled={disabled}
        onClick={onClick}
        className="mt-5 w-full"
        title={buttonTitle}
        aria-label={buttonAriaLabel}
      >
        {buttonLabel}
      </Button>
    </Card>
  );
}

function AccountsSkeleton() {
  return (
    <div className="space-y-5">
      <Card className="p-5">
        <div className="flex items-center gap-4">
          <Skeleton className="h-14 w-14 rounded-2xl" />
          <div className="space-y-2">
            <Skeleton className="h-4 w-42" />
            <Skeleton className="h-6 w-48" />
            <Skeleton className="h-3 w-64 max-w-full" />
          </div>
        </div>
      </Card>
      <div className="grid gap-4 [grid-template-columns:repeat(auto-fit,minmax(280px,1fr))]">
        {Array.from({ length: 3 }).map((_, index) => (
          <Card key={index} className="space-y-4 p-5">
            <Skeleton className="h-10 w-10 rounded-xl" />
            <Skeleton className="h-4 w-28" />
            <Skeleton className="h-3 w-full" />
            <Skeleton className="h-3 w-4/5" />
            <Skeleton className="h-10 w-full rounded-xl" />
          </Card>
        ))}
      </div>
    </div>
  );
}
