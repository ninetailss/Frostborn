import { invoke } from "@tauri-apps/api/core";

import {
  AppError,
  type AccountSummary,
  type AccountsView,
  type AppErrorPayload,
  type AppInfo,
  type CancelTaskResult,
  type ConfigPatch,
  type ConfigView,
  type ConsoleHistory,
  type CreateInstanceInput,
  type CaptureHabitsInput,
  type CatalogInstallResult,
  type CatalogListVersionsInput,
  type CatalogProjectDetails,
  type CatalogSearchInput,
  type CatalogSearchResult,
  type CatalogSource,
  type CatalogSourceStatus,
  type CatalogVersion,
  type ContentType,
  type CrashAnalysis,
  type ElybyFlow,
  type HabitApplyReport,
  type HabitsSnapshot,
  type ImportPreview,
  type InstalledFile,
  type InstanceDetail,
  type InstanceListResult,
  type InstancePatch,
  type IntegrityReport,
  type JavaRequirement,
  type JavaRuntime,
  type LaunchStarted,
  type LoaderKind,
  type LoaderVersionList,
  type MicrosoftFlow,
  type MicrosoftPollResult,
  type MinecraftVersionList,
  type ModUpdateApplyResult,
  type ModUpdatesResult,
  type OfflinePreview,
  type P2pHostStatus,
  type P2pJoinResult,
  type P2pPreview,
  type P2pStatusResponse,
  type RestoreReport,
  type WorldBackup,
  type WorldInfo,
} from "./types";

function looksLikeAppError(value: unknown): value is AppErrorPayload {
  if (typeof value !== "object" || value === null) return false;
  const candidate = value as Record<string, unknown>;
  return typeof candidate.code === "string" && typeof candidate.message === "string";
}

/** Приводит любую ошибку (AppError из Rust, строку, неизвестное) к AppError. */
export function toAppError(error: unknown): AppError {
  if (error instanceof AppError) return error;
  if (looksLikeAppError(error)) {
    return new AppError({
      code: error.code,
      message: error.message,
      details: typeof error.details === "string" ? error.details : null,
    });
  }
  if (typeof error === "string") {
    return new AppError({ code: "IPC_ERROR", message: error });
  }
  if (error instanceof Error) {
    return new AppError({ code: "IPC_ERROR", message: error.message });
  }
  return new AppError({
    code: "IPC_ERROR",
    message: "Неизвестная ошибка при обращении к ядру Frostborn.",
  });
}

export function errorMessage(error: unknown): string {
  return toAppError(error).message;
}

/** Типизированные обёртки над Tauri-командами Этапа 1. */
export const api = {
  getAppInfo: (): Promise<AppInfo> => invoke<AppInfo>("get_app_info"),

  getConfig: (): Promise<ConfigView> => invoke<ConfigView>("get_config"),
  updateConfig: (patch: ConfigPatch): Promise<ConfigView> =>
    invoke<ConfigView>("update_config", { patch }),

  listInstances: (): Promise<InstanceListResult> => invoke<InstanceListResult>("list_instances"),
  getInstance: (instanceId: string): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("get_instance", { instanceId }),
  createInstance: (input: CreateInstanceInput): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("create_instance", { input }),
  updateInstance: (instanceId: string, patch: InstancePatch): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("update_instance", { instanceId, patch }),
  deleteInstance: (instanceId: string): Promise<void> =>
    invoke<void>("delete_instance", { instanceId }),
  cancelTask: (taskId: string): Promise<CancelTaskResult> =>
    invoke<CancelTaskResult>("cancel_task", { taskId }),

  listAccounts: (): Promise<AccountsView> => invoke<AccountsView>("list_accounts"),
  previewOfflineUuid: (nick: string): Promise<OfflinePreview> =>
    invoke<OfflinePreview>("preview_offline_uuid", { nick }),
  addOfflineAccount: (nick: string): Promise<AccountsView> =>
    invoke<AccountsView>("add_offline_account", { nick }),
  setActiveAccount: (accountId: string): Promise<AccountsView> =>
    invoke<AccountsView>("set_active_account", { accountId }),
  removeAccount: (accountId: string): Promise<AccountsView> =>
    invoke<AccountsView>("remove_account", { accountId }),
  beginMicrosoftLogin: (): Promise<MicrosoftFlow> =>
    invoke<MicrosoftFlow>("begin_microsoft_login"),
  pollMicrosoftLogin: (flowId: string): Promise<MicrosoftPollResult> =>
    invoke<MicrosoftPollResult>("poll_microsoft_login", { flowId }),
  cancelMicrosoftLogin: (flowId: string): Promise<void> =>
    invoke<void>("cancel_microsoft_login", { flowId }),
  beginElybyLogin: (): Promise<ElybyFlow> => invoke<ElybyFlow>("begin_elyby_login"),
  completeElybyLogin: (flowId: string): Promise<AccountsView> =>
    invoke<AccountsView>("complete_elyby_login", { flowId }),
  cancelElybyLogin: (flowId: string): Promise<void> =>
    invoke<void>("cancel_elyby_login", { flowId }),
  refreshAccount: (accountId: string): Promise<AccountsView> =>
    invoke<AccountsView>("refresh_account", { accountId }),

  previewImport: (path: string): Promise<ImportPreview> =>
    invoke<ImportPreview>("preview_import", { path }),
  importInstance: (
    path: string,
    nameOverride?: string | null,
    taskId?: string,
  ): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("import_instance", {
      path,
      nameOverride: nameOverride ?? null,
      taskId: taskId ?? null,
    }),
  getHabits: (): Promise<HabitsSnapshot | null> => invoke<HabitsSnapshot | null>("get_habits"),
  captureHabits: (
    instanceId: string,
    items: CaptureHabitsInput,
    taskId?: string,
  ): Promise<HabitsSnapshot> =>
    invoke<HabitsSnapshot>("capture_habits", {
      instanceId,
      items,
      taskId: taskId ?? null,
    }),
  clearHabits: (): Promise<void> => invoke<void>("clear_habits"),
  applyHabits: (instanceId: string): Promise<HabitApplyReport> =>
    invoke<HabitApplyReport>("apply_habits", { instanceId }),
  listWorlds: (instanceId: string): Promise<WorldInfo[]> =>
    invoke<WorldInfo[]>("list_worlds", { instanceId }),
  listWorldBackups: (instanceId: string): Promise<WorldBackup[]> =>
    invoke<WorldBackup[]>("list_world_backups", { instanceId }),
  createWorldBackup: (
    instanceId: string,
    worldName?: string | null,
    taskId?: string,
  ): Promise<WorldBackup[]> =>
    invoke<WorldBackup[]>("create_world_backup", {
      instanceId,
      worldName: worldName ?? null,
      taskId: taskId ?? null,
    }),
  restoreWorldBackup: (
    instanceId: string,
    backupId: string,
    taskId?: string,
  ): Promise<RestoreReport> =>
    invoke<RestoreReport>("restore_world_backup", {
      instanceId,
      backupId,
      taskId: taskId ?? null,
    }),
  deleteWorldBackup: (instanceId: string, backupId: string): Promise<void> =>
    invoke<void>("delete_world_backup", { instanceId, backupId }),

  catalogSourcesStatus: (): Promise<CatalogSourceStatus[]> =>
    invoke<CatalogSourceStatus[]>("catalog_sources_status"),
  catalogSearch: (query: CatalogSearchInput): Promise<CatalogSearchResult> =>
    invoke<CatalogSearchResult>("catalog_search", { query }),
  catalogGetProject: (
    source: CatalogSource,
    projectId: string,
    contentType: ContentType,
  ): Promise<CatalogProjectDetails> =>
    invoke<CatalogProjectDetails>("catalog_get_project", { source, projectId, contentType }),
  catalogListVersions: (input: CatalogListVersionsInput): Promise<CatalogVersion[]> =>
    invoke<CatalogVersion[]>("catalog_list_versions", {
      source: input.source,
      projectId: input.projectId,
      instanceId: input.instanceId ?? null,
      contentType: input.contentType ?? null,
      gameVersion: input.gameVersion ?? null,
      loaderKind: input.loaderKind ?? null,
    }),
  catalogGetIcon: (url: string): Promise<string | null> =>
    invoke<string | null>("catalog_get_icon", { url }),
  catalogInstall: (
    instanceId: string,
    source: CatalogSource,
    contentType: ContentType,
    projectId: string,
    versionId?: string | null,
    taskId?: string,
  ): Promise<CatalogInstallResult> =>
    invoke<CatalogInstallResult>("catalog_install", {
      instanceId,
      source,
      contentType,
      projectId,
      versionId: versionId ?? null,
      taskId: taskId ?? null,
    }),
  catalogImportModpack: (
    filePath: string,
    nameOverride?: string | null,
    taskId?: string,
  ): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("catalog_import_modpack", {
      filePath,
      nameOverride: nameOverride ?? null,
      taskId: taskId ?? null,
    }),
  catalogInstallModpack: (
    source: CatalogSource,
    projectId: string,
    versionId: string,
    nameOverride?: string | null,
    taskId?: string,
  ): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("catalog_install_modpack", {
      source,
      projectId,
      versionId,
      nameOverride: nameOverride ?? null,
      taskId: taskId ?? null,
    }),
  catalogListInstalled: (instanceId: string): Promise<InstalledFile[]> =>
    invoke<InstalledFile[]>("catalog_list_installed", { instanceId }),
  catalogSetFileEnabled: (
    instanceId: string,
    relativeDir: string,
    fileName: string,
    enabled: boolean,
  ): Promise<InstalledFile> =>
    invoke<InstalledFile>("catalog_set_file_enabled", {
      instanceId,
      relativeDir,
      fileName,
      enabled,
    }),
  catalogDeleteFile: (instanceId: string, relativeDir: string, fileName: string): Promise<void> =>
    invoke<void>("catalog_delete_file", { instanceId, relativeDir, fileName }),
  catalogCheckModUpdates: (instanceId: string): Promise<ModUpdatesResult> =>
    invoke<ModUpdatesResult>("catalog_check_mod_updates", { instanceId }),
  catalogApplyModUpdates: (
    instanceId: string,
    fileNames: string[],
    taskId?: string,
  ): Promise<ModUpdateApplyResult[]> =>
    invoke<ModUpdateApplyResult[]>("catalog_apply_mod_updates", {
      instanceId,
      fileNames,
      taskId: taskId ?? null,
    }),

  p2pStartHost: (instanceId: string): Promise<P2pHostStatus> =>
    invoke<P2pHostStatus>("p2p_start_host", { instanceId }),
  p2pStopHost: (): Promise<P2pHostStatus> => invoke<P2pHostStatus>("p2p_stop_host"),
  p2pGetStatus: (): Promise<P2pStatusResponse> => invoke<P2pStatusResponse>("p2p_get_status"),
  p2pPreviewJoin: (code: string, targetInstanceId?: string | null): Promise<P2pPreview> =>
    invoke<P2pPreview>("p2p_preview_join", {
      code,
      targetInstanceId: targetInstanceId ?? null,
    }),
  p2pJoin: (
    code: string,
    targetInstanceId?: string | null,
    taskId?: string,
  ): Promise<P2pJoinResult> =>
    invoke<P2pJoinResult>("p2p_join", {
      code,
      targetInstanceId: targetInstanceId ?? null,
      taskId: taskId ?? null,
    }),

  detectJavaRuntimes: (): Promise<JavaRuntime[]> => invoke<JavaRuntime[]>("detect_java_runtimes"),
  getJavaRequirement: (minecraftVersion: string): Promise<JavaRequirement> =>
    invoke<JavaRequirement>("get_java_requirement", { minecraftVersion }),
  installJavaRuntime: (major: number, taskId?: string): Promise<JavaRuntime> =>
    invoke<JavaRuntime>("install_java_runtime", { major, taskId: taskId ?? null }),
  ensureJava: (instanceId: string, taskId?: string): Promise<JavaRuntime> =>
    invoke<JavaRuntime>("ensure_java", { instanceId, taskId: taskId ?? null }),

  listMinecraftVersions: (): Promise<MinecraftVersionList> =>
    invoke<MinecraftVersionList>("list_minecraft_versions"),
  listLoaderVersions: (
    loaderKind: LoaderKind,
    minecraftVersion: string,
  ): Promise<LoaderVersionList> =>
    invoke<LoaderVersionList>("list_loader_versions", { loaderKind, minecraftVersion }),
  installLoader: (
    instanceId: string,
    loaderKind: LoaderKind,
    loaderVersion: string,
    taskId?: string,
  ): Promise<InstanceDetail> =>
    invoke<InstanceDetail>("install_loader", {
      instanceId,
      loaderKind,
      loaderVersion,
      taskId: taskId ?? null,
    }),
  ensureInstanceFiles: (instanceId: string, taskId?: string): Promise<IntegrityReport> =>
    invoke<IntegrityReport>("ensure_instance_files", { instanceId, taskId: taskId ?? null }),
  verifyInstanceFiles: (
    instanceId: string,
    repair: boolean,
    taskId?: string,
  ): Promise<IntegrityReport> =>
    invoke<IntegrityReport>("verify_instance_files", {
      instanceId,
      repair,
      taskId: taskId ?? null,
    }),
  launchInstance: (instanceId: string): Promise<LaunchStarted> =>
    invoke<LaunchStarted>("launch_instance", { instanceId }),
  stopInstance: (instanceId: string): Promise<void> =>
    invoke<void>("stop_instance", { instanceId }),
  getConsoleHistory: (instanceId: string): Promise<ConsoleHistory> =>
    invoke<ConsoleHistory>("get_console_history", { instanceId }),
  analyzeLastCrash: (instanceId: string): Promise<CrashAnalysis | null> =>
    invoke<CrashAnalysis | null>("analyze_last_crash", { instanceId }),
};

export function findActiveAccount(view: AccountsView | null): AccountSummary | null {
  if (!view || !view.activeAccountId) return null;
  return view.accounts.find((account) => account.id === view.activeAccountId) ?? null;
}

/**
 * Аккаунт, с которым будет запущена сборка (порядок как в backend `resolve_launch_account`):
 * сохранённый за сборкой → глобальный активный → первый.
 */
export function findLaunchAccount(
  view: AccountsView | null,
  preferredAccountId?: string | null,
): AccountSummary | null {
  if (!view || view.accounts.length === 0) return null;
  if (preferredAccountId) {
    const preferred = view.accounts.find((account) => account.id === preferredAccountId);
    if (preferred) return preferred;
  }
  return findActiveAccount(view) ?? view.accounts[0] ?? null;
}
