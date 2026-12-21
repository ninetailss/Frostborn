// DTO зеркально повторяют IPC-типы Rust (camelCase).

export type JvmPreset = "standard" | "g1gc" | "zgc";
export type MemoryMode = "auto" | "manual";
export type JavaMode = "auto" | "manual";
export type LoaderKind = "vanilla" | "fabric" | "quilt" | "forge" | "neoforge";
export type SourceKind = "created" | "imported" | "modpack" | "p2p";
export type AccountType = "microsoft" | "elyby" | "offline";

export interface AppErrorPayload {
  code: string;
  message: string;
  details?: string | null;
}

export class AppError extends Error {
  readonly code: string;
  readonly details?: string | null;

  constructor(payload: AppErrorPayload) {
    super(payload.message);
    this.name = "AppError";
    this.code = payload.code;
    this.details = payload.details ?? null;
  }
}

export interface AppInfo {
  name: string;
  version: string;
  os: string;
  arch: string;
  dataDir: string;
}

export interface MemorySettings {
  mode: MemoryMode;
  minMb: number;
  maxMb: number;
}

export interface WindowSettings {
  width: number;
  height: number;
  fullscreen: boolean;
}

export interface JavaSettings {
  mode: JavaMode;
  major: number | null;
  executable: string | null;
}

export interface JvmSettings {
  preset: JvmPreset;
  extraArgs: string[];
}

export interface QuickJoinSettings {
  server: string | null;
  port: number;
}

export interface HabitsConfig {
  enabled: boolean;
  applyOnCreate: boolean;
  applyOnImport: boolean;
  applyOptions: boolean;
  applyServers: boolean;
  applyResourcepacks: boolean;
}

export interface BackupsConfig {
  beforeLaunch: boolean;
  beforeSync: boolean;
  keepPerWorld: number;
}

export interface P2pConfig {
  preferUpnp: boolean;
}

export interface JavaConfig {
  preferLocalRuntime: boolean;
}

export interface ConfigView {
  schemaVersion: number;
  language: string;
  microsoftClientId: string;
  elybyClientId: string;
  elybyClientSecretSet: boolean;
  elybyClientSecretHint: string | null;
  curseforgeApiKeySet: boolean;
  curseforgeApiKeyHint: string | null;
  /** Действующий ключ встроен в сборку (пользовательский ключ не задан). */
  curseforgeApiKeyBuiltin: boolean;
  /** В сборку вшит ключ CurseForge. */
  curseforgeApiKeyBuiltinAvailable: boolean;
  defaultMemory: MemorySettings;
  defaultJvmPreset: JvmPreset;
  defaultWindow: WindowSettings;
  habits: HabitsConfig;
  backups: BackupsConfig;
  p2p: P2pConfig;
  java: JavaConfig;
}

export interface ConfigPatch {
  language?: string;
  microsoftClientId?: string;
  elybyClientId?: string;
  /** Пустая строка очищает сохранённый секрет; отсутствие поля — оставить как есть. */
  elybyClientSecret?: string;
  /** Пустая строка очищает сохранённый ключ; отсутствие поля — оставить как есть. */
  curseforgeApiKey?: string;
  defaultMemory?: MemorySettings;
  defaultJvmPreset?: JvmPreset;
  defaultWindow?: WindowSettings;
  habits?: HabitsConfig;
  backups?: BackupsConfig;
  p2p?: P2pConfig;
  java?: JavaConfig;
}

export interface InstanceSource {
  kind: SourceKind;
  details: unknown | null;
}

export interface LoaderInfo {
  kind: LoaderKind;
  version: string | null;
  resolvedVersionId: string | null;
}

export interface LastSession {
  exitCode: number | null;
  finishedAt: string | null;
  stoppedByUser: boolean | null;
  crashCategory: string | null;
}

export interface InstanceDto {
  schemaVersion: number;
  id: string;
  name: string;
  createdAt: string;
  updatedAt: string;
  source: InstanceSource;
  minecraftVersion: string;
  loader: LoaderInfo;
  java: JavaSettings;
  memory: MemorySettings;
  jvm: JvmSettings;
  window: WindowSettings;
  quickJoin: QuickJoinSettings;
  lastAccountId: string | null;
  playtimeSeconds: number;
  lastPlayedAt: string | null;
  lastSession: LastSession | null;
}

export interface InstancePaths {
  instanceDir: string;
  gameDir: string;
  modsDir: string;
  savesDir: string;
  backupsDir: string;
}

export interface InstanceDetail extends InstanceDto {
  paths: InstancePaths;
  running: boolean;
  /** Игровое окно инициализировано (только при running = true). */
  gameReady: boolean;
}

export interface InstanceListResult {
  instances: InstanceDetail[];
  warnings: string[];
}

export interface CreateInstanceInput {
  name: string;
  minecraftVersion: string;
  loaderKind?: LoaderKind;
  loaderVersion?: string | null;
  taskId?: string | null;
}

export interface LoaderVersion {
  version: string;
  stable: boolean;
}

export interface LoaderVersionList {
  versions: LoaderVersion[];
}

export interface InstancePatch {
  name?: string;
  memory?: MemorySettings;
  jvm?: JvmSettings;
  window?: WindowSettings;
  quickJoin?: QuickJoinSettings;
  java?: JavaSettings;
}

export interface CancelTaskResult {
  taskId: string;
  cancelled: boolean;
}

export interface AccountSummary {
  id: string;
  type: AccountType;
  username: string;
  uuid: string;
  createdAt: string;
  lastUsedAt: string | null;
  skinUrl: string | null;
  active: boolean;
  needsReauth: boolean;
}

export interface AccountsView {
  activeAccountId: string | null;
  accounts: AccountSummary[];
}

export interface OfflinePreview {
  username: string;
  uuid: string;
  uuidHex: string;
}

export interface DataChangedEvent {
  entity: string;
  instanceId?: string | null;
}

export interface TaskProgress {
  taskId: string;
  kind: string;
  stage: string;
  label: string;
  current: number;
  total: number | null;
  bytesDone: number | null;
  bytesTotal: number | null;
  percent: number | null;
  message: string | null;
}

export interface JavaRuntime {
  executable: string;
  major: number;
  version: string;
  arch: string;
  vendor: string;
  source: "local" | "system" | "manual" | string;
}

export interface JavaRequirement {
  requiredMajor: number;
}

export interface MinecraftVersion {
  id: string;
  versionType: string;
  releaseTime: string | null;
}

export interface MinecraftVersionList {
  versions: MinecraftVersion[];
  source: string;
}

export interface IntegrityReport {
  checked: number;
  ok: number;
  missing: number;
  corrupt: number;
  repaired: number;
  unrepaired: number;
}

export interface LaunchStarted {
  sessionId: string;
  instanceId: string;
  startedAt: string;
}

export interface LogLine {
  seq: number;
  stream: string;
  level: string;
  line: string;
  timestamp: string;
}

export interface CulpritMod {
  name: string;
  fileName: string | null;
  reason: string;
}

export interface CrashAnalysis {
  category: string;
  title: string;
  summary: string;
  culpritMods: CulpritMod[];
  recommendations: string[];
  evidence: string[];
  reportPath: string | null;
  logPath: string | null;
  exitCode: number | null;
  analyzedAt: string;
  requiredJavaMajor: number | null;
}

export interface SessionSummary {
  sessionId: string;
  running: boolean;
  ready: boolean;
  startedAt: string;
  exitCode: number | null;
  stoppedByUser: boolean;
  finishedAt: string | null;
  crashAnalysis: CrashAnalysis | null;
}

export interface ConsoleHistory {
  session: SessionSummary | null;
  lines: LogLine[];
}

export interface GameLogEvent {
  instanceId: string;
  sessionId: string;
  lines: LogLine[];
}

export interface GameStateEvent {
  instanceId: string;
  sessionId: string;
  state: "starting" | "running" | "exited" | "failed";
  exitCode?: number | null;
  stoppedByUser?: boolean | null;
  crashAnalysis?: CrashAnalysis | null;
}

// --- Этап 5: OAuth, импорт, привычки, бэкапы ---

export interface MicrosoftFlow {
  flowId: string;
  userCode: string;
  verificationUri: string;
  expiresIn: number;
  interval: number;
  message: string | null;
}

export interface MicrosoftPollResult {
  status: "pending" | "slow_down" | "complete";
  interval: number | null;
  accounts: AccountsView | null;
}

export interface ElybyFlow {
  flowId: string;
  authUrl: string;
  redirectUri: string;
  expiresIn: number;
}

export interface ImportCategorySummary {
  key: string;
  label: string;
  files: number;
  bytes: number;
}

export interface ImportContentSummary {
  categories: ImportCategorySummary[];
  optionsTxt: boolean;
  serversDat: boolean;
}

export interface ImportPreview {
  source: string;
  sourceLabel: string;
  path: string;
  name: string;
  minecraftVersion: string;
  loaderKind: LoaderKind;
  loaderVersion: string | null;
  contentSummary: ImportContentSummary;
  warnings: string[];
  memoryMaxMb: number | null;
  jvmArgs: string[];
  supported: boolean;
}

export interface HabitsSnapshot {
  capturedAt: string;
  sourceInstanceId: string;
  sourceInstanceName: string;
  optionsTxt: boolean;
  serversDat: boolean;
  resourcepackCount: number;
  sizeBytes: number;
}

export interface CaptureHabitsInput {
  optionsTxt: boolean;
  serversDat: boolean;
  resourcepacks: boolean;
}

export interface HabitApplyReport {
  optionsTxt: boolean;
  serversDat: boolean;
  resourcepacks: number;
  bytes: number;
}

export interface WorldInfo {
  name: string;
  sizeBytes: number;
  modifiedAt: string | null;
  backupCount: number;
}

export type BackupTrigger = "manual" | "before_launch" | "before_sync" | "before_restore";

export interface WorldBackup {
  id: string;
  worldName: string;
  createdAt: string;
  trigger: BackupTrigger;
  fileCount: number;
  totalBytes: number;
  instanceId: string;
  minecraftVersion: string;
}

export interface RestoreReport {
  worldName: string;
  filesRestored: number;
  bytesRestored: number;
  preRestoreBackupId: string | null;
}

// --- Этап 6: каталог контента и менеджер модов ---

export type CatalogSource = "modrinth" | "curseforge";
export type ContentType = "mod" | "modpack" | "resourcepack" | "shader";

export interface CatalogSourceStatus {
  source: CatalogSource;
  enabled: boolean;
  reason: string | null;
  message: string | null;
}

export interface CatalogProjectSummary {
  source: CatalogSource;
  id: string;
  slug: string | null;
  title: string;
  description: string;
  author: string | null;
  iconUrl: string | null;
  downloads: number;
  follows: number;
  categories: string[];
  projectType: ContentType;
  dateUpdated: string | null;
}

export interface CatalogProjectDetails extends CatalogProjectSummary {
  body: string | null;
  sourceUrl: string | null;
}

export interface CatalogDependency {
  projectId: string | null;
  versionId: string | null;
  dependencyType: string;
}

export interface CatalogVersionFile {
  url: string;
  filename: string;
  sha1: string | null;
  sha512: string | null;
  size: number | null;
}

export interface CatalogVersion {
  source: CatalogSource;
  projectId: string;
  id: string;
  name: string;
  versionNumber: string;
  versionType: string;
  gameVersions: string[];
  loaders: string[];
  datePublished: string | null;
  downloads: number;
  file: CatalogVersionFile;
  dependencies: CatalogDependency[];
}

export interface CatalogSearchResult {
  items: CatalogProjectSummary[];
  total: number;
  offset: number;
  limit: number;
  statuses: CatalogSourceStatus[];
}

export interface CatalogSearchInput {
  contentType?: ContentType;
  query?: string;
  instanceId?: string;
  sourceFilter?: "all" | "modrinth" | "curseforge";
  offset?: number;
  limit?: number;
}

export interface CatalogListVersionsInput {
  source: CatalogSource;
  projectId: string;
  instanceId?: string;
  contentType?: ContentType;
  gameVersion?: string;
  loaderKind?: LoaderKind;
}

export interface CatalogInstallResult {
  projectId: string;
  versionId: string;
  versionNumber: string;
  fileName: string;
  installedFiles: string[];
  dependenciesInstalled: string[];
  skippedDependencies: string[];
}

export interface InstalledFile {
  fileName: string;
  relativeDir: "mods" | "resourcepacks" | "shaderpacks";
  isDirectory: boolean;
  sizeBytes: number;
  enabled: boolean;
  sha1: string | null;
  source: CatalogSource | null;
  projectId: string | null;
  versionId: string | null;
  versionNumber: string | null;
  /** Человеческое название мода из его метаданных (например, «Sodium»). */
  displayName: string | null;
}

export interface ModUpdate {
  fileName: string;
  projectTitle: string;
  currentVersion: string;
  latestVersion: string;
  source: CatalogSource;
  downloadUrl: string | null;
  fileNameNew: string;
  sha1: string | null;
  sha512: string | null;
  size: number | null;
  versionId: string;
  projectId: string;
  versionNumber: string;
  enabled: boolean;
}

export interface ModUpdatesResult {
  updates: ModUpdate[];
  checked: number;
  unknown: number;
}

export interface ModUpdateApplyResult {
  fileName: string;
  success: boolean;
  newFileName: string | null;
  error: string | null;
}

// --- Этап 7: P2P-раздача и синхронизация ---

export interface P2pHostStatus {
  active: boolean;
  state: "idle" | "starting" | "online" | "stopping" | "error" | string;
  instanceId: string | null;
  instanceName: string | null;
  channel: "upnp" | "cloudflared" | string | null;
  localPort: number | null;
  url: string | null;
  code: string | null;
  warning: string | null;
  error: string | null;
  message: string | null;
  filesCount: number;
  filesBytes: number;
}

export interface P2pClientStatus {
  state: string;
  message: string | null;
  error: string | null;
}

export interface P2pStatusResponse {
  host: P2pHostStatus;
  client: P2pClientStatus;
}

export interface P2pStatusEvent {
  role: "host" | "client";
  state: string;
  channel?: string | null;
  url?: string | null;
  code?: string | null;
  localPort?: number | null;
  error?: string | null;
  message?: string | null;
}

export interface P2pProfile {
  name: string;
  minecraftVersion: string;
  loaderKind: LoaderKind;
  loaderVersion: string | null;
  suggestedJavaMajor: number;
}

export interface P2pDiffFile {
  path: string;
  size: number;
  sha1: string;
}

export interface P2pPreview {
  profile: P2pProfile;
  shareUrl: string;
  filesTotal: number;
  filesBytes: number;
  targetInstanceId: string | null;
  targetInstanceName: string | null;
  willCreateNew: boolean;
  missing: P2pDiffFile[];
  changed: P2pDiffFile[];
  extra: string[];
  downloadFiles: number;
  downloadBytes: number;
  skippedFiles: number;
  emptyWarning: boolean;
}

export interface P2pJoinResult {
  instanceId: string;
  instanceName: string;
  createdNew: boolean;
  downloaded: number;
  removed: number;
  skipped: number;
  bytesDownloaded: number;
  filesTotal: number;
}
